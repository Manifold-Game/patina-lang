//! A run's frames, and the table that says what they are a copy of.
//!
//! Code reads and writes a component's vars in its frame. A frame is a copy of the
//! entity's parts, so every entry (an event's dispatch, a resumed call, a predicted
//! handler, a call on another entity) works on a **frame table**: the frame of each
//! component the run reaches, and beside them whose parts they are and, for each
//! part code may change, what the run started from. The table is what makes three
//! rules hold in one place instead of in every entry:
//!
//! - **A part is written only when it differs from what the run started from.** For
//!   a part the entity carries that is the bytes the host gave; for one it lacks,
//!   the encoding of its declared starting values. So a run that changes nothing
//!   writes nothing, wherever it runs: a predicted run on the player's machine never
//!   writes the server-only part it does not have.
//! - **A part the entity lacks is inserted when code changes it**, so the var
//!   sticks (the player's machine, which only predicts, writes instead: the engine
//!   decides there).
//! - **Across a call on another entity the bundle is the one truth**: lowered code
//!   flushes the caller's frames to it before the call and reloads them from it
//!   after, so a call chain that comes back to an entity the run already holds sees
//!   its changes and loses none, and a call that fails is undone by the engine's
//!   journal alone. (The host shows a run its own staged writes.)
//!
//! - **A predicted run takes the server's own parts at its blocks.** Its frames are
//!   decoded when it starts, outside any `server { }`. The part of plain vars is
//!   the server's alone (the presser is not sent it), so on the server the run
//!   reads it again when its outermost block opens and writes it when that block
//!   closes: the block sees what the entity holds, and the part is touched only
//!   inside a block, whether or not the engine stages it outside one.
//!
//! The table:
//!
//! | Offset | Value |
//! |---|---|
//! | `4 * c` | component `c`'s frame, or 0 when the run does not reach it (`ctx_offset`) |
//! | `H` | the entity's handle (`i64`) |
//! | `H + 8` | the call's bundle (`i32`) |
//! | `H + 16 + 12 * g` | part `g`: whether the entity carries it, and the bytes the run started from (pointer, length) |
//!
//! `H` is the frame pointers' end, rounded up to eight.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::ctx_offset;
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy, runtime};

use patina_sema::Audience;

use crate::decls::{Part, type_id};
use crate::glue::{Frame, Glue, decode_name, encode_name};

/// `patina.frames.new(size) -> ptr`: `size` bytes of the call's heap, zeroed.
pub const NEW: &str = "patina.frames.new";
/// `patina.frames.table(entity, bundle) -> ctx`: an empty frame table for the
/// entity.
pub const TABLE: &str = "patina.frames.table";
/// `patina.frames.flush(ctx)`: write each part that differs from what the run
/// started from.
pub const FLUSH: &str = patina_ir::FLUSH_FRAMES;
/// `patina.frames.reload(ctx)`: read the table's parts again from the bundle.
pub const RELOAD: &str = patina_ir::RELOAD_FRAMES;

/// `patina.frames.block_open(ctx)`: what a predicted run's frames can only take
/// from the server's side of things, taken when its outermost `server { }` opens
/// on the server: the parts the presser is not sent (the plain vars), and the
/// settings that name an asset only the server can resolve.
pub const BLOCK_OPEN: &str = "patina.frames.block_open";
/// `patina.frames.block_close(ctx)`: write the parts the presser is not sent that
/// the block changed, before the outermost `server { }` closes.
pub const BLOCK_CLOSE: &str = "patina.frames.block_close";

/// Whether a part is the server's alone: the presser's machine is never sent it,
/// so a predicted run reads and writes it only inside `server { }`.
fn servers_own(part: &Part) -> bool {
    !part.settings && part.audience == Audience::Server
}

/// `patina.bulk.part.<part key>`: a part's shared bulk read ([`Glue::bulk_fn`])
/// [lists-seams S7].
pub fn bulk_part_name(mod_id: &str, part: &Part) -> String {
    format!("patina.bulk.part.{}", part.key(mod_id))
}

/// How a flat value of type `t` is kept in an eight-byte cell.
fn cell_mem(t: ValTy) -> MemTy {
    match t {
        ValTy::I32 => MemTy::I32,
        ValTy::I64 => MemTy::I64,
        _ => MemTy::F64,
    }
}

/// `patina.frames.load.<c>(ctx)`: component `c`'s frame into the table, every
/// part of it.
pub fn load_name(c: usize) -> String {
    format!("patina.frames.load.{c}")
}

/// `patina.frames.flush.<c>(ctx)`: write back what changed of component `c`
/// alone.
/// Which parts a write-back writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Written {
    /// Every part the run changed.
    All,
    /// Only the server's own ([`BLOCK_CLOSE`]).
    ServersOwn,
    /// Only a client component's vars (a client frame run, E5).
    ClientVars,
}

/// [`Glue::client_flush_fn`]'s name for component `c`.
pub fn client_flush_name(c: usize) -> String {
    format!("patina.frames.flush_client.{c}")
}

pub fn flush_one_name(c: usize) -> String {
    format!("patina.frames.flush.{c}")
}

/// `patina.frames.load.<c>.<loads>.<writes>(ctx)`: the same for a run that
/// touches only some of the component's parts ([`Touch`]): `loads` are the parts
/// read from the entity and `writes` those of them the run may change, a bit each
/// by the part's place in the component.
pub fn load_some_name(c: usize, loads: u32, writes: u32) -> String {
    format!("patina.frames.load.{c}.{loads}.{writes}")
}

/// A part's record says the entity lacks it (0) or carries it (1), and the bytes
/// the run started from; or that the run does not write it back: it was not read
/// at all ([`UNREAD`]) or only to be read ([`READ_ONLY`]).
const UNREAD: i32 = 2;
const READ_ONLY: i32 = 3;

/// Which parts of the components a run reaches it reads, and which of those it
/// may change: for each component of the mod, a bit a part. A run that says
/// nothing of itself touches all of them.
#[derive(Clone, Debug)]
pub struct Touch {
    pub loads: Vec<u32>,
    pub writes: Vec<u32>,
}

impl Touch {
    pub fn all(frames: &[Frame<'_>]) -> Touch {
        Touch {
            loads: vec![u32::MAX; frames.len()],
            writes: vec![u32::MAX; frames.len()],
        }
    }

    /// What a client run touches [P6; rung 14]: the parts of its component and of
    /// what it needs that its body reads, by its summary `access` (the ones this
    /// machine does not have read as absent), and it may change only its
    /// component's vars, this machine's own (E5), when the body writes one. With no
    /// summary, every part of each, and its vars (criterion 4's C07: a client run
    /// read every part whether its body did or not, 774 fuel for an empty one).
    pub fn client(
        frames: &[Frame<'_>],
        reach: &[usize],
        access: Option<&patina_sema::access::Access>,
    ) -> Touch {
        let mut t = Touch {
            loads: vec![0; frames.len()],
            writes: vec![0; frames.len()],
        };
        let touched = access.map(|a| Touch::of(frames, a));
        for &c in reach {
            t.loads[c] = touched.as_ref().map_or(u32::MAX, |x| x.loads[c]);
        }
        // The client component's own vars, this machine's (E5).
        if let Some(&own) = reach.first() {
            for (k, part) in frames[own].parts.iter().enumerate() {
                if crate::decls::client_vars_part(frames[own].component, part) {
                    t.writes[own] |= 1u32 << k;
                }
            }
            if let Some(x) = &touched {
                t.writes[own] &= x.writes[own];
            }
        }
        t
    }

    /// What a function with summary `access` touches. A part it may change is
    /// read too: a part is written whole.
    pub fn of(frames: &[Frame<'_>], access: &patina_sema::access::Access) -> Touch {
        let mut t = Touch {
            loads: vec![0; frames.len()],
            writes: vec![0; frames.len()],
        };
        for (c, fr) in frames.iter().enumerate() {
            for (k, part) in fr.parts.iter().enumerate() {
                let bit = 1u32 << k;
                if part.settings {
                    if access.reads_settings(c as u16) {
                        t.loads[c] |= bit;
                    }
                    continue;
                }
                if part.vars.iter().any(|v| access.writes_var(c as u16, *v)) {
                    t.writes[c] |= bit;
                    t.loads[c] |= bit;
                } else if part.vars.iter().any(|v| access.reads_var(c as u16, *v)) {
                    t.loads[c] |= bit;
                }
            }
        }
        t
    }

    /// Whether the run may change anything of the components `reach`.
    pub fn writes_any(&self, reach: &[usize]) -> bool {
        reach.iter().any(|&c| self.writes[c] != 0)
    }
}

/// `patina.frames.carries.<c>(bundle, entity) -> bool`: whether the entity carries
/// component `c` (its base part).
pub fn carries_name(c: usize) -> String {
    format!("patina.frames.carries.{c}")
}

/// Where a table keeps what.
#[derive(Clone, Debug)]
pub struct Layout {
    /// `H`.
    pub header: u32,
    /// The slot `g` of each part code may change, by component and part index.
    slots: Vec<Vec<Option<u32>>>,
    /// How many such parts there are.
    pub parts: u32,
    pub size: u32,
}

/// One part's record in the table.
const RECORD: u32 = 12;

impl Layout {
    pub fn of(frames: &[Frame<'_>]) -> Layout {
        let header = (frames.len() as u32 * 4 + 7) & !7;
        let mut parts = 0;
        let slots = frames
            .iter()
            .map(|fr| {
                fr.parts
                    .iter()
                    .map(|p| {
                        (!p.settings && !p.vars.is_empty()).then(|| {
                            parts += 1;
                            parts - 1
                        })
                    })
                    .collect()
            })
            .collect();
        Layout {
            header,
            slots,
            parts,
            size: (header + 16 + RECORD * parts + 7) & !7,
        }
    }

    fn entity(&self) -> u32 {
        self.header
    }
    fn bundle(&self) -> u32 {
        self.header + 8
    }
    /// Where part `g`'s record starts.
    fn record(&self, g: u32) -> u32 {
        self.header + 16 + RECORD * g
    }
    /// The records, as one region: for saving and restoring with the frames.
    pub fn records(&self) -> (u32, u32) {
        (self.header + 16, RECORD * self.parts)
    }
}

/// How large the one fixed answer area is.
const ANSWER_AREA: usize = 32;

impl Glue<'_> {
    /// One fixed place in the module's memory where a host function writes an
    /// answer of at most `size` bytes that the caller takes out at once (a part's
    /// bytes, an entity's lasting id, a call's reply as it returns). A place from
    /// the call's heap cost each of them an allocation; nothing is asked of the
    /// host between an answer being written and read, so they can share one.
    pub(crate) fn answer_area(m: &mut Module, size: u32) -> Operand {
        assert!(size as usize <= ANSWER_AREA, "an answer of {size} bytes");
        let mut area = b"\0an answer".to_vec();
        area.resize(ANSWER_AREA, 0);
        Operand::Data(m.data(area))
    }

    fn bundle_if(&self) -> String {
        format!("manifold:ecs/resource-bundle@{}", self.resolved.version)
    }

    /// Read part `key` of `entity` from `bundle`: whether it is there, and its
    /// bytes.
    fn read_part(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        bundle: Operand,
        entity: Operand,
        part: &Part,
    ) -> Result<(Local, Local, Local), String> {
        self.read_type(b, m, bundle, entity, type_id(&part.key(self.key_ns)))
    }

    /// Read the component of type `ty` (a part of the mod's, or a dependency's
    /// component's base part) of `entity` from `bundle`: whether it is there, and
    /// its bytes [X4].
    pub(crate) fn read_type(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        bundle: Operand,
        entity: Operand,
        ty: u64,
    ) -> Result<(Local, Local, Local), String> {
        const READ: &str = "[method]resource-bundle-handle.read-entity-component";
        let iface = self.bundle_if();
        let (read_c, read_sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        // Where the host writes its answer: one fixed place for every read of a
        // part, since each answer is taken out before anything else is asked. (A
        // place from the call's heap cost each read an allocation.)
        let r = Self::answer_area(m, self.types.size(&opt).max(4));
        let args = vec![bundle, entity, i64c(ty as i64), r.clone()];
        self.checked(&read_sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read_c,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, r.clone(), 0);
        let ptr = b.load(MemTy::I32, r.clone(), po);
        let len = b.load(MemTy::I32, r, po + 4);
        Ok((has, ptr, len))
    }

    /// [`patina_ir::bulk_entry`] of `getter`, the getter of var `var` of component
    /// `c` (`None`: another mod's component, or a setting): `(rows, n) -> values`,
    /// one row a list item, eight bytes a cell: whether it was read (1) and then
    /// the var's flat values, as the getter gives them [lists-seams S7]. It asks
    /// the shared entry of the var's part ([`bulk_part_name`]) for every entity at
    /// once, by the var's place and width, then reads each entity that part's
    /// entry could not through the getter itself (which fails the run, or starts
    /// from the declared value, as it does). A var the mod can't read so is read
    /// through the getter for every entity.
    pub fn bulk_fn(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
        getter: &str,
        ty: patina_sema::Ty,
        var: Option<(usize, usize)>,
    ) -> Result<(Function, Option<Function>), String> {
        let width = patina_ir::lower::flat(ty);
        let row = 8 * (width.len() as i32 + 1);
        let mut b = FnBuilder::new(
            patina_ir::bulk_entry(getter),
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (rows, n) = (b.param(0), b.param(1));
        let entity_row = patina_ir::ENTITY_BYTES as i32;
        let part = var.and_then(|(c, vi)| {
            let fr = frames.get(c)?;
            let p = fr
                .parts
                .iter()
                .find(|p| !p.settings && p.vars.contains(&vi))?;
            Some((fr, p, vi))
        });
        // The part's shared entry, made once for every var of the part that is read
        // so (the caller adds it when the module has none yet).
        let (out, shared) = match part {
            Some((fr, part, vi)) => {
                let name = bulk_part_name(self.key_ns, part);
                let shared = (m.function(&name).is_none())
                    .then(|| self.bulk_part_fn(m, fr, part, &name))
                    .transpose()?;
                let offset = fr.layout.var(vi).offset as i32;
                let out = b.call_fn(
                    &name,
                    vec![l(rows), l(n), i32c(offset), i32c(width.len() as i32)],
                    &[ValTy::I32],
                )[0];
                (out, shared)
            }
            None => {
                let bytes = b.bin32(BinOp::Mul, l(n), i32c(row));
                let out = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
                (out, None)
            }
        };
        // Each item the part's entry did not read (its flag 0): through the getter.
        let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(j), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let dest = b.bin32(BinOp::Mul, l(j), i32c(row));
            let dest = b.bin32(BinOp::Add, l(out), l(dest));
            let read = b.load(MemTy::I64, l(dest), 0);
            let unread = b.un(UnOp::Eqz, ValTy::I64, l(read));
            b.if_(l(unread), |b| {
                let at = b.bin32(BinOp::Mul, l(j), i32c(entity_row));
                let at = b.bin32(BinOp::Add, l(rows), l(at));
                let handle = b.load(MemTy::I64, l(at), 0);
                let id = b.load(MemTy::I64, l(at), 8);
                let r = b.call_fn(
                    &patina_ir::remote_entry(getter),
                    vec![l(handle), l(id)],
                    &width,
                );
                for (k, (v, t)) in r.iter().zip(&width).enumerate() {
                    b.store(cell_mem(*t), l(dest), 8 * (k as u32 + 1), l(*v));
                }
            });
            b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out)]);
        Ok((b.finish(), shared))
    }

    /// [`bulk_part_name`]: `(rows, n, offset, width) -> values`, part `part` of
    /// frame `fr` read for every entity of a list in one `read-entity-components`
    /// [lists-seams S7]. Each row of `values` is a flag (1: read) and `width`
    /// cells: the cells at `offset` of a scratch frame the part's bytes were
    /// decoded into, over the part's declared starting values. An entity without
    /// the part is left unread (flag 0) for its getter.
    fn bulk_part_fn(
        &self,
        m: &mut Module,
        fr: &Frame<'_>,
        part: &Part,
        name: &str,
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(name, vec![ValTy::I32; 4], vec![ValTy::I32]);
        let (rows, n, offset, width) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let cells = b.bin32(BinOp::Mul, l(width), i32c(8));
        let row = b.bin32(BinOp::Add, l(cells), i32c(8));
        let bytes = b.bin32(BinOp::Mul, l(n), l(row));
        let out = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
        let entity_row = patina_ir::ENTITY_BYTES as i32;
        const READ: &str = "[method]resource-bundle-handle.read-entity-components";
        let iface = self.bundle_if();
        let (read_c, read_sig) = self.import(m, &iface, READ)?;
        let ents_bytes = b.bin32(BinOp::Mul, l(n), i32c(8));
        let ents = b.call_fn(runtime::ALLOC, vec![l(ents_bytes), i32c(8)], &[ValTy::I32])[0];
        let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(j), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(j), i32c(entity_row));
            let at = b.bin32(BinOp::Add, l(rows), l(at));
            let handle = b.load(MemTy::I64, l(at), 0);
            let to = b.bin32(BinOp::Mul, l(j), i32c(8));
            let to = b.bin32(BinOp::Add, l(ents), l(to));
            b.store(MemTy::I64, l(to), 0, l(handle));
            b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let rp = Self::alloc(&mut b, 16, 8);
        let bundle = Operand::Global(self.bundle_global);
        let ty_id = type_id(&part.key(self.key_ns));
        let args = vec![bundle, i64c(ty_id as i64), l(ents), l(n), l(rp)];
        self.checked(&read_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read_c,
            args,
            results: vec![],
        });
        let data = b.load(MemTy::I32, l(rp), 0);
        let sizes = b.load(MemTy::I32, l(rp), 8);
        // The part's vars at their declared values, once: each entity's decode
        // starts from a copy, so a var an older record lacks reads as its start.
        let size = fr.layout.size.max(8) as i32;
        let starts = b.call_fn(runtime::ALLOC, vec![i32c(size), i32c(8)], &[ValTy::I32])[0];
        let scratch = b.call_fn(runtime::ALLOC, vec![i32c(size), i32c(8)], &[ValTy::I32])[0];
        let text = self.text_form();
        for &vi in &part.vars {
            let (_, vty, init) = part.member(fr.component, vi);
            Glue::store_start(
                &mut b,
                m,
                starts,
                fr.layout.var(vi).offset,
                vty,
                init,
                text.as_ref(),
            )?;
        }
        let off = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(j), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(j), i32c(4));
            let at = b.bin32(BinOp::Add, l(sizes), l(at));
            let len = b.load(MemTy::I32, l(at), 0);
            let dest = b.bin32(BinOp::Mul, l(j), l(row));
            let dest = b.bin32(BinOp::Add, l(out), l(dest));
            let present = b.bin32(BinOp::Ne, l(len), i32c(-1));
            b.if_(l(present), |b| {
                b.emit(Inst::Copy {
                    dst: l(scratch),
                    src: l(starts),
                    len: i32c(size),
                });
                let from = b.bin32(BinOp::Add, l(data), l(off));
                b.call_fn(
                    &decode_name(self.key_ns, part),
                    vec![l(from), l(len), l(scratch)],
                    &[],
                );
                b.store(MemTy::I64, l(dest), 0, i64c(1));
                let to = b.bin32(BinOp::Add, l(dest), i32c(8));
                let src = b.bin32(BinOp::Add, l(scratch), l(offset));
                b.emit(Inst::Copy {
                    dst: l(to),
                    src: l(src),
                    len: l(cells),
                });
                b.assign(off, Expr::Bin(BinOp::Add, ValTy::I32, l(off), l(len)));
            });
            b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out)]);
        Ok(b.finish())
    }

    /// The functions every run's frames go through.
    ///
    /// `late_settings` says, for each component, whether its settings are decoded
    /// again when a block opens ([`BLOCK_OPEN`]).
    pub fn frame_fns(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
        late_settings: &[bool],
    ) -> Result<Vec<Function>, String> {
        let lay = Layout::of(frames);
        let mut out = vec![new_fn(), table_fn(&lay)];
        for (c, fr) in frames.iter().enumerate() {
            if fr.parts.is_empty() {
                continue;
            }
            out.push(self.carries_fn(m, c, fr)?);
            out.push(self.load_fn(m, &lay, c, fr, None)?);
        }
        if self.part_states {
            // A mod with runs that say what they touch: each component's
            // write-back is a function of its own, which such a run calls for the
            // components it may change, and the write-back of every frame calls
            // for each frame there is. (One function for all looked at every
            // component the mod has, which made a call onto another entity cost
            // more in a larger mod.)
            let mut all = FnBuilder::new(FLUSH, vec![ValTy::I32], vec![]);
            let ctx = all.param(0);
            let none = all.un(UnOp::Eqz, ValTy::I32, l(ctx));
            all.if_(l(none), |b| b.ret(vec![]));
            for (c, _) in frames.iter().enumerate() {
                if lay.slots[c].iter().all(Option::is_none) {
                    continue;
                }
                out.push(self.flush_fn(
                    m,
                    &lay,
                    frames,
                    &flush_one_name(c),
                    Written::All,
                    Some(c),
                )?);
                let frame = all.load(MemTy::I32, l(ctx), ctx_offset(c as u16));
                all.if_(l(frame), |b| {
                    b.call_fn(&flush_one_name(c), vec![l(ctx)], &[]);
                });
            }
            all.ret(vec![]);
            out.push(all.finish());
        } else {
            out.push(self.flush_fn(m, &lay, frames, FLUSH, Written::All, None)?);
        }
        out.push(self.reload_fn(m, &lay, frames)?);
        out.push(self.block_open_fn(m, &lay, frames, late_settings)?);
        out.push(self.flush_fn(m, &lay, frames, BLOCK_CLOSE, Written::ServersOwn, None)?);
        Ok(out)
    }

    /// [`BLOCK_OPEN`].
    fn block_open_fn(
        &self,
        m: &mut Module,
        lay: &Layout,
        frames: &[Frame<'_>],
        late_settings: &[bool],
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(BLOCK_OPEN, vec![ValTy::I32], vec![]);
        let ctx = b.param(0);
        // A block that opens before the run's frames do (the entry's own) has
        // nothing to take.
        let none = b.un(UnOp::Eqz, ValTy::I32, l(ctx));
        b.if_(l(none), |b| b.ret(vec![]));
        let entity = b.load(MemTy::I64, l(ctx), lay.entity());
        let bundle = b.load(MemTy::I32, l(ctx), lay.bundle());
        let mut failure = Ok(());
        for (c, fr) in frames.iter().enumerate() {
            if !late_settings.get(c).copied().unwrap_or(false) {
                continue;
            }
            let Some(part) = fr.parts.iter().find(|p| p.settings) else {
                continue;
            };
            let frame = b.load(MemTy::I32, l(ctx), ctx_offset(c as u16));
            b.if_(l(frame), |b| {
                let (has, ptr, len) = match self.read_part(b, m, l(bundle), l(entity), part) {
                    Ok(x) => x,
                    Err(e) => {
                        failure = Err(e);
                        return;
                    }
                };
                // Decoded again inside the block, where the key glue asks.
                b.if_(l(has), |b| {
                    b.call_fn(
                        &decode_name(self.key_ns, part),
                        vec![l(ptr), l(len), l(frame)],
                        &[],
                    );
                });
            });
        }
        failure?;
        // The parts the presser is not sent, as the entity holds them now: what
        // the block reads, and what its changes are compared with at its close.
        self.reload_parts(&mut b, m, lay, frames, ctx, true)?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    fn carries_fn(&self, m: &mut Module, c: usize, fr: &Frame<'_>) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            carries_name(c),
            vec![ValTy::I32, ValTy::I64],
            vec![ValTy::I32],
        );
        let (bundle, entity) = (b.param(0), b.param(1));
        let (has, _, _) = self.read_part(&mut b, m, l(bundle), l(entity), &fr.parts[0])?;
        // And each dependency's component it needs: its base part [K2a].
        for n in &fr.component.needs {
            if let Some(&id) = self.foreign_types.get(&n.component) {
                let (theirs, _, _) = self.read_type(&mut b, m, l(bundle), l(entity), id)?;
                b.assign(has, Expr::Bin(BinOp::And, ValTy::I32, l(has), l(theirs)));
            }
        }
        b.ret(vec![l(has)]);
        Ok(b.finish())
    }

    /// Component `c`'s load: every part of it, or with `touch` (the parts read,
    /// the parts the run may change) only those.
    fn load_fn(
        &self,
        m: &mut Module,
        lay: &Layout,
        c: usize,
        fr: &Frame<'_>,
        touch: Option<(u32, u32)>,
    ) -> Result<Function, String> {
        let name = match touch {
            Some((loads, writes)) => load_some_name(c, loads, writes),
            None => load_name(c),
        };
        let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![]);
        let ctx = b.param(0);
        let frame = b.call_fn(NEW, vec![i32c(fr.layout.size.max(8) as i32)], &[ValTy::I32])[0];
        // Each frame starts at its declared values, then takes what the entity holds.
        let text = self.text_form();
        for (i, var) in fr.component.vars.iter().enumerate() {
            Self::store_start(
                &mut b,
                m,
                frame,
                fr.layout.var(i).offset,
                var.ty,
                &var.init,
                text.as_ref(),
            )?;
        }
        // A text setting is its words, as data may write them: shown as written,
        // a message once read [C11; screens-text-1]. On an engine that keys the
        // words data writes, it is the engine's message, its default the literal's
        // [data-text-keys E2].
        let setting_words = crate::decls::component_words(self.bundle);
        let setting_text = if setting_words { text.as_ref() } else { None };
        for (i, s) in fr.component.settings.iter().enumerate() {
            Self::store_start(
                &mut b,
                m,
                frame,
                fr.layout.setting(i).offset,
                s.ty,
                &s.init,
                setting_text,
            )?;
        }
        let entity = b.load(MemTy::I64, l(ctx), lay.entity());
        let bundle = b.load(MemTy::I32, l(ctx), lay.bundle());
        for (k, part) in fr.parts.iter().enumerate() {
            if part.vars.is_empty() {
                continue;
            }
            let read = touch.is_none_or(|(loads, _)| loads & (1 << k) != 0);
            let written = touch.is_none_or(|(_, writes)| writes & (1 << k) != 0);
            if !read {
                // Not read at all: the run leaves it alone.
                if let Some(g) = lay.slots[c][k] {
                    b.store(MemTy::I32, l(ctx), lay.record(g), i32c(UNREAD));
                }
                continue;
            }
            let (has, ptr, len) = self.read_part(&mut b, m, l(bundle), l(entity), part)?;
            b.if_(l(has), |b| {
                b.call_fn(
                    &decode_name(self.key_ns, part),
                    vec![l(ptr), l(len), l(frame)],
                    &[],
                );
            });
            // Settings are only read.
            let Some(g) = lay.slots[c][k] else { continue };
            let at = lay.record(g);
            if !written {
                b.store(MemTy::I32, l(ctx), at, i32c(READ_ONLY));
                // Client code reads the owner's vars only where the part is: a
                // record that is only read keeps whether it is ([`Self::owners_fn`]).
                if part.audience == Audience::Owner && self.owner_reads.borrow().contains(&c) {
                    b.store(MemTy::I32, l(ctx), at + 4, l(has));
                }
                continue;
            }
            // A part the entity lacks starts from its declared values.
            let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
            b.if_(l(absent), |b| {
                let enc = b.call_fn(
                    &encode_name(self.key_ns, part),
                    vec![l(frame)],
                    &[ValTy::I32, ValTy::I32],
                );
                b.assign(ptr, Expr::Op(l(enc[0])));
                b.assign(len, Expr::Op(l(enc[1])));
            });
            b.store(MemTy::I32, l(ctx), at, l(has));
            b.store(MemTy::I32, l(ctx), at + 4, l(ptr));
            b.store(MemTy::I32, l(ctx), at + 8, l(len));
        }
        if text.is_some() && !setting_words {
            for (i, s) in fr.component.settings.iter().enumerate() {
                if s.ty != patina_sema::Ty::Text {
                    continue;
                }
                let at = fr.layout.setting(i).offset;
                let p = b.load(MemTy::I32, l(frame), at);
                let n = b.load(MemTy::I32, l(frame), at + 4);
                let made = b.call_fn(patina_ir::text::PLAIN, vec![l(p), l(n)], &[ValTy::I32; 2]);
                b.store(MemTy::I32, l(frame), at, l(made[0]));
                b.store(MemTy::I32, l(frame), at + 4, l(made[1]));
            }
        }
        b.store(MemTy::I32, l(ctx), ctx_offset(c as u16), l(frame));
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`patina_ir::OWNERS_PART`] for component `c`: client code is about to read a
    /// `sync(owner)` var of it. The engine sends an `Owner` part to the machine of
    /// the client controlling the entity and to no other, so on any other machine
    /// the entity doesn't carry the part, which the run's load of it noted in the
    /// part's record. Not carried: the run is marked faulted, as `me` marks it
    /// before there is one, and the calling client code returns
    /// (`client::client_faults`): nothing is reported, since nothing went wrong.
    ///
    /// The record of a part a run only reads says so and keeps whether the entity
    /// carries it beside that ([`Self::load_fn`]); one the run may write back says
    /// it directly; one never read counts as not carried.
    pub(crate) fn owners_fn(
        &self,
        frames: &[Frame<'_>],
        c: usize,
        faulted: patina_ir::GlobalId,
    ) -> Result<Function, String> {
        let lay = Layout::of(frames);
        let g = frames
            .get(c)
            .and_then(|fr| {
                let k = fr
                    .parts
                    .iter()
                    .position(|p| !p.settings && p.audience == Audience::Owner)?;
                lay.slots[c][k]
            })
            .ok_or_else(|| {
                format!("client code reads an owner's var of component {c}, which has none")
            })?;
        let at = lay.record(g);
        let mut b = FnBuilder::new(
            format!("{}{c}", patina_ir::OWNERS_PART),
            vec![ValTy::I32],
            vec![],
        );
        let ctx = b.param(0);
        let state = b.load(MemTy::I32, l(ctx), at);
        let only_read = b.bin32(BinOp::Eq, l(state), i32c(READ_ONLY));
        b.if_(l(only_read), |b| {
            b.assign(
                state,
                Expr::Load {
                    ty: MemTy::I32,
                    addr: l(ctx),
                    offset: at + 4,
                },
            );
        });
        let absent = b.bin32(BinOp::Ne, l(state), i32c(1));
        b.if_(l(absent), |b| {
            b.emit(Inst::SetGlobal(faulted, i32c(1)));
        });
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// The loads the entries asked for that are not a component's whole
    /// ([`Self::open_frames_touching`]), each once.
    pub fn loads_asked_for(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
    ) -> Result<Vec<Function>, String> {
        let lay = Layout::of(frames);
        let asked: Vec<(usize, u32, u32)> = self.some_loads.borrow().iter().copied().collect();
        let mut out = Vec::new();
        for (c, loads, writes) in asked {
            out.push(self.load_fn(m, &lay, c, &frames[c], Some((loads, writes)))?);
        }
        Ok(out)
    }

    /// Write back what a run that says what it touches may have changed: each
    /// component it may change, by that component's own write-back.
    pub(crate) fn flush_touched(
        &self,
        b: &mut FnBuilder,
        reach: &[usize],
        touch: &Touch,
        ctx: Local,
    ) {
        for &c in reach {
            if touch.writes[c] != 0 {
                b.call_fn(&flush_one_name(c), vec![l(ctx)], &[]);
            }
        }
    }

    /// `patina.frames.flush_client.<c>`: client component `c`'s vars written back
    /// after a frame run changed them (its client-only part, E5), and nothing else.
    pub(crate) fn client_flush_fn(
        &self,
        m: &mut Module,
        frames: &[Frame<'_>],
        c: usize,
    ) -> Result<Function, String> {
        let lay = Layout::of(frames);
        self.flush_fn(
            m,
            &lay,
            frames,
            &client_flush_name(c),
            Written::ClientVars,
            Some(c),
        )
    }

    /// `then`, inside `if cond` when there is one.
    fn when(b: &mut FnBuilder, cond: Option<Local>, then: impl FnOnce(&mut FnBuilder)) {
        match cond {
            Some(c) => b.if_(l(c), then),
            None => then(b),
        }
    }

    /// [`FLUSH`], or with [`Written::ServersOwn`] [`BLOCK_CLOSE`]: only the
    /// server's own parts.
    fn flush_fn(
        &self,
        m: &mut Module,
        lay: &Layout,
        frames: &[Frame<'_>],
        name: &str,
        which: Written,
        only: Option<usize>,
    ) -> Result<Function, String> {
        const WRITE: &str = "[method]resource-bundle-handle.write-entity-component";
        const INSERT: &str = "[method]resource-bundle-handle.insert-entity-component";
        let iface = self.bundle_if();
        let (write_c, write_sig) = self.import(m, &iface, WRITE)?;
        let (insert_c, insert_sig) = self.import(m, &iface, INSERT)?;
        let pred = self.pred_global;
        let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![]);
        let ctx = b.param(0);
        // Code with no frames (a struct's function the engine calls) has no table.
        let none = b.un(UnOp::Eqz, ValTy::I32, l(ctx));
        b.if_(l(none), |b| b.ret(vec![]));
        let entity = b.load(MemTy::I64, l(ctx), lay.entity());
        let bundle = b.load(MemTy::I32, l(ctx), lay.bundle());
        // The player's machine in a predicted run only predicts: it never adds a
        // part to a body.
        let s = b.set(ValTy::I32, Expr::Op(Operand::Global(pred)));
        let predicting = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(s), |b| {
            let server = b.load(MemTy::I32, l(s), crate::predicted::SERVER_RUN);
            let not = b.un(UnOp::Eqz, ValTy::I32, l(server));
            b.assign(predicting, Expr::Op(l(not)));
        });
        let mut failure = Ok(());
        for (c, fr) in frames.iter().enumerate() {
            if lay.slots[c].iter().all(Option::is_none) || only.is_some_and(|o| o != c) {
                continue;
            }
            let frame = b.load(MemTy::I32, l(ctx), ctx_offset(c as u16));
            b.if_(l(frame), |b| {
                for (k, part) in fr.parts.iter().enumerate() {
                    let Some(g) = lay.slots[c][k] else { continue };
                    if which == Written::ServersOwn && !servers_own(part) {
                        continue;
                    }
                    // A client frame run writes back its component's own vars, and
                    // nothing it read of what the server sends [P6; rung 14, E5].
                    if which == Written::ClientVars
                        && !crate::decls::client_vars_part(fr.component, part)
                    {
                        continue;
                    }
                    let at = lay.record(g);
                    let has = b.load(MemTy::I32, l(ctx), at);
                    // A part the run only read, or did not read, is not its to
                    // write back.
                    let tracked = self.part_states.then(|| {
                        let kept = b.bin32(BinOp::GeU, l(has), i32c(UNREAD));
                        b.un(UnOp::Eqz, ValTy::I32, l(kept))
                    });
                    // In a component with a map, a part none of whose vars the run
                    // wrote is as it was: not encoded to see (the whole map).
                    let tracked = match fr.layout.dirty {
                        Some(d) => {
                            let mask = part.vars.iter().fold(0u64, |m, &v| {
                                m | patina_ir::frame::FrameLayout::dirty_bit(v)
                            });
                            let word = b.load(MemTy::I64, l(frame), d);
                            let hit = b.bin64(BinOp::And, l(word), i64c(mask as i64));
                            let wrote = b.bin64(BinOp::Ne, l(hit), i64c(0));
                            Some(match tracked {
                                Some(t) => b.bin32(BinOp::And, l(t), l(wrote)),
                                None => wrote,
                            })
                        }
                        None => tracked,
                    };
                    let mut inner = Ok(());
                    Self::when(b, tracked, |b| {
                        let ptr = b.load(MemTy::I32, l(ctx), at + 4);
                        let len = b.load(MemTy::I32, l(ctx), at + 8);
                        let enc = b.call_fn(
                            &encode_name(self.key_ns, part),
                            vec![l(frame)],
                            &[ValTy::I32, ValTy::I32],
                        );
                        let same = b.call_fn(
                            runtime::STR_EQ,
                            vec![l(ptr), l(len), l(enc[0]), l(enc[1])],
                            &[ValTy::I32],
                        )[0];
                        let changed = b.un(UnOp::Eqz, ValTy::I32, l(same));
                        let args = vec![
                            l(bundle),
                            l(entity),
                            i64c(type_id(&part.key(self.key_ns)) as i64),
                            l(enc[0]),
                            l(enc[1]),
                        ];
                        if let Err(e) = self
                            .checked(&write_sig, &args, b)
                            .and_then(|()| self.checked(&insert_sig, &args, b))
                        {
                            inner = Err(e);
                        }
                        b.if_(l(changed), |b| {
                            // A part the entity carries is written; one it lacks is
                            // inserted, so the var sticks.
                            let write = b.bin32(BinOp::Or, l(has), l(predicting));
                            b.if_else(
                                l(write),
                                |b| {
                                    b.emit(Inst::Call {
                                        callee: write_c.clone(),
                                        args: args.clone(),
                                        results: vec![],
                                    });
                                },
                                |b| {
                                    b.emit(Inst::Call {
                                        callee: insert_c.clone(),
                                        args: args.clone(),
                                        results: vec![],
                                    });
                                    b.store(MemTy::I32, l(ctx), at, i32c(1));
                                },
                            );
                            // What is staged now is what a later flush compares with.
                            b.store(MemTy::I32, l(ctx), at + 4, l(enc[0]));
                            b.store(MemTy::I32, l(ctx), at + 8, l(enc[1]));
                        });
                    });
                    if let Err(e) = inner {
                        failure = Err(e);
                    }
                }
            });
        }
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    fn reload_fn(
        &self,
        m: &mut Module,
        lay: &Layout,
        frames: &[Frame<'_>],
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(RELOAD, vec![ValTy::I32], vec![]);
        let ctx = b.param(0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(ctx));
        b.if_(l(none), |b| b.ret(vec![]));
        self.reload_parts(&mut b, m, lay, frames, ctx, false)?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// Read the table's parts again from the bundle into their frames, and note
    /// them as what the run now starts from; with `own`, only the server's own
    /// parts.
    fn reload_parts(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        lay: &Layout,
        frames: &[Frame<'_>],
        ctx: Local,
        own: bool,
    ) -> Result<(), String> {
        let entity = b.load(MemTy::I64, l(ctx), lay.entity());
        let bundle = b.load(MemTy::I32, l(ctx), lay.bundle());
        let mut failure = Ok(());
        for (c, fr) in frames.iter().enumerate() {
            let wanted =
                |k: usize, part: &Part| lay.slots[c][k].filter(|_| !own || servers_own(part));
            if !fr
                .parts
                .iter()
                .enumerate()
                .any(|(k, p)| wanted(k, p).is_some())
            {
                continue;
            }
            let frame = b.load(MemTy::I32, l(ctx), ctx_offset(c as u16));
            b.if_(l(frame), |b| {
                for (k, part) in fr.parts.iter().enumerate() {
                    let Some(g) = wanted(k, part) else { continue };
                    let at = lay.record(g);
                    // A part the run never read has nothing to read again.
                    let state = self.part_states.then(|| b.load(MemTy::I32, l(ctx), at));
                    let read = state.map(|s| b.bin32(BinOp::Ne, l(s), i32c(UNREAD)));
                    let mut inner = Ok(());
                    Self::when(b, read, |b| {
                        let (has, ptr, len) = match self.read_part(b, m, l(bundle), l(entity), part)
                        {
                            Ok(x) => x,
                            Err(e) => {
                                inner = Err(e);
                                return;
                            }
                        };
                        // A part still absent was not changed by anyone: the frame
                        // keeps its values.
                        b.if_(l(has), |b| {
                            b.call_fn(
                                &decode_name(self.key_ns, part),
                                vec![l(ptr), l(len), l(frame)],
                                &[],
                            );
                            // What a part the run writes back now starts from.
                            let written = state.map(|s| b.bin32(BinOp::Ne, l(s), i32c(READ_ONLY)));
                            Self::when(b, written, |b| {
                                b.store(MemTy::I32, l(ctx), at, i32c(1));
                                b.store(MemTy::I32, l(ctx), at + 4, l(ptr));
                                b.store(MemTy::I32, l(ctx), at + 8, l(len));
                            });
                        });
                    });
                    if let Err(e) = inner {
                        failure = Err(e);
                        return;
                    }
                }
            });
        }
        failure
    }

    /// A new frame table for `entity` in `bundle`, holding the frames of the
    /// components `reach` (each must be carried: [`Self::carries`]), every part of
    /// each.
    pub(crate) fn open_frames(
        &self,
        b: &mut FnBuilder,
        frames: &[Frame<'_>],
        reach: &[usize],
        bundle: Operand,
        entity: Operand,
    ) -> Local {
        self.open_frames_touching(b, frames, reach, &Touch::all(frames), bundle, entity)
    }

    /// [`Self::open_frames`] for a run that says what it touches: only those
    /// parts are read, and only the ones it may change are written back.
    pub(crate) fn open_frames_touching(
        &self,
        b: &mut FnBuilder,
        frames: &[Frame<'_>],
        reach: &[usize],
        touch: &Touch,
        bundle: Operand,
        entity: Operand,
    ) -> Local {
        let ctx = b.call_fn(TABLE, vec![entity, bundle], &[ValTy::I32])[0];
        for &c in reach {
            let parts = &frames[c].parts;
            if parts.is_empty() {
                continue;
            }
            // The component's parts that hold anything, and those of them a run
            // can change (settings are only read).
            let (mut every, mut writable) = (0u32, 0u32);
            for (k, p) in parts.iter().enumerate() {
                if !p.vars.is_empty() {
                    every |= 1 << k;
                    if !p.settings {
                        writable |= 1 << k;
                    }
                }
            }
            let (loads, writes) = (touch.loads[c] & every, touch.writes[c] & writable);
            if (loads, writes) == (every, writable) {
                b.call_fn(&load_name(c), vec![l(ctx)], &[]);
            } else if loads != 0 {
                self.some_loads.borrow_mut().insert((c, loads, writes));
                b.call_fn(&load_some_name(c, loads, writes), vec![l(ctx)], &[]);
            }
            // A component the run touches nothing of has no frame: its slot in
            // the table stays empty, and nothing of it is written back.
        }
        ctx
    }

    /// [`patina_ir::ADD_COMPONENT`] for component `c`: when the entity doesn't carry
    /// it, each of its parts inserted with its declared starting bytes (`parts`:
    /// each part's type id and bytes). The run's journal undoes it with the rest
    /// [rung 13].
    pub fn add_fn(
        &self,
        m: &mut Module,
        c: usize,
        parts: &[(u64, Vec<u8>)],
    ) -> Result<Function, String> {
        const INSERT: &str = "[method]resource-bundle-handle.insert-entity-component";
        let iface = self.bundle_if();
        let (insert_c, insert_sig) = self.import(m, &iface, INSERT)?;
        let mut b = FnBuilder::new(
            format!("{}{c}", patina_ir::ADD_COMPONENT),
            vec![ValTy::I64, ValTy::I64],
            vec![],
        );
        let entity = b.param(0);
        let bundle = b.set(ValTy::I32, Expr::Op(Operand::Global(self.bundle_global)));
        let has = b.call_fn(&carries_name(c), vec![l(bundle), l(entity)], &[ValTy::I32])[0];
        b.if_(l(has), |b| b.ret(vec![]));
        for (type_id, bytes) in parts {
            let d = m.data(bytes.clone());
            let args = vec![
                l(bundle),
                l(entity),
                i64c(*type_id as i64),
                Operand::Data(d),
                i32c(bytes.len() as i32),
            ];
            self.checked(&insert_sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: insert_c.clone(),
                args,
                results: vec![],
            });
        }
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// Whether `entity` carries component `c`.
    pub(crate) fn carries(
        &self,
        b: &mut FnBuilder,
        frames: &[Frame<'_>],
        c: usize,
        bundle: Operand,
        entity: Operand,
    ) -> Local {
        if frames[c].parts.is_empty() {
            return b.set(ValTy::I32, Expr::Op(i32c(1)));
        }
        b.call_fn(&carries_name(c), vec![bundle, entity], &[ValTy::I32])[0]
    }

    /// Write back what the run changed.
    pub(crate) fn flush_frames(b: &mut FnBuilder, ctx: Local) {
        b.call_fn(FLUSH, vec![l(ctx)], &[]);
    }
}

/// [`NEW`].
fn new_fn() -> Function {
    let mut b = FnBuilder::new(NEW, vec![ValTy::I32], vec![ValTy::I32]);
    let size = b.bin32(BinOp::Add, l(b.param(0)), i32c(7));
    let size = b.bin32(BinOp::And, l(size), i32c(!7));
    let p = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    // One instruction whatever the size: a loop here made every call onto another
    // entity cost in proportion to the number of components in the mod.
    b.emit(Inst::Zero {
        dst: l(p),
        len: l(size),
    });
    b.ret(vec![l(p)]);
    b.finish()
}

/// [`TABLE`].
fn table_fn(lay: &Layout) -> Function {
    let mut b = FnBuilder::new(TABLE, vec![ValTy::I64, ValTy::I32], vec![ValTy::I32]);
    let ctx = b.call_fn(NEW, vec![i32c(lay.size as i32)], &[ValTy::I32])[0];
    b.store(MemTy::I64, l(ctx), lay.entity(), l(b.param(0)));
    b.store(MemTy::I32, l(ctx), lay.bundle(), l(b.param(1)));
    b.ret(vec![l(ctx)]);
    b.finish()
}
