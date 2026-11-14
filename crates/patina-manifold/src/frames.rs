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

/// `patina.frames.load.<c>(ctx, loads, writes)`: component `c`'s frame into the
/// table. `loads` and `writes` are sets of the component's parts, a bit each by
/// the part's place in it: the parts read from the entity, and those of them the
/// run may change ([`Touch`]).
pub fn load_name(c: usize) -> String {
    format!("patina.frames.load.{c}")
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

impl Glue<'_> {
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
        const READ: &str = "[method]resource-bundle-handle.read-entity-component";
        let iface = self.bundle_if();
        let (read_c, read_sig) = self.import(m, &iface, READ)?;
        let opt = self.types.result_of(&iface, READ)?;
        let (po, _) = self.types.option_payload(&opt)?;
        let r = Self::alloc(b, self.types.size(&opt).max(4), 8);
        let args = vec![
            bundle,
            entity,
            i64c(type_id(&part.key(self.mod_id)) as i64),
            l(r),
        ];
        self.checked(&read_sig, &args, b)?;
        b.emit(Inst::Call {
            callee: read_c,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(r), 0);
        let ptr = b.load(MemTy::I32, l(r), po);
        let len = b.load(MemTy::I32, l(r), po + 4);
        Ok((has, ptr, len))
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
            out.push(self.load_fn(m, &lay, c, fr)?);
        }
        out.push(self.flush_fn(m, &lay, frames, FLUSH, false)?);
        out.push(self.reload_fn(m, &lay, frames)?);
        out.push(self.block_open_fn(m, &lay, frames, late_settings)?);
        out.push(self.flush_fn(m, &lay, frames, BLOCK_CLOSE, true)?);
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
                        &decode_name(self.mod_id, part),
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
        b.ret(vec![l(has)]);
        Ok(b.finish())
    }

    fn load_fn(
        &self,
        m: &mut Module,
        lay: &Layout,
        c: usize,
        fr: &Frame<'_>,
    ) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            load_name(c),
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (ctx, loads, writes) = (b.param(0), b.param(1), b.param(2));
        let frame = b.call_fn(NEW, vec![i32c(fr.layout.size.max(8) as i32)], &[ValTy::I32])[0];
        // Each frame starts at its declared values, then takes what the entity holds.
        for (i, var) in fr.component.vars.iter().enumerate() {
            Self::store_start(&mut b, m, frame, fr.layout.var(i).offset, var.ty, &var.init)?;
        }
        for (i, s) in fr.component.settings.iter().enumerate() {
            Self::store_start(&mut b, m, frame, fr.layout.setting(i).offset, s.ty, &s.init)?;
        }
        let entity = b.load(MemTy::I64, l(ctx), lay.entity());
        let bundle = b.load(MemTy::I32, l(ctx), lay.bundle());
        let mut failure = Ok(());
        for (k, part) in fr.parts.iter().enumerate() {
            if part.vars.is_empty() {
                continue;
            }
            let bit = i32c(1 << k);
            let wanted = b.bin32(BinOp::And, l(loads), bit.clone());
            let has = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let ptr = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let len = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.if_(l(wanted), |b| {
                let (h, p, n) = match self.read_part(b, m, l(bundle), l(entity), part) {
                    Ok(x) => x,
                    Err(e) => {
                        failure = Err(e);
                        return;
                    }
                };
                b.assign(has, Expr::Op(l(h)));
                b.assign(ptr, Expr::Op(l(p)));
                b.assign(len, Expr::Op(l(n)));
                b.if_(l(h), |b| {
                    b.call_fn(
                        &decode_name(self.mod_id, part),
                        vec![l(p), l(n), l(frame)],
                        &[],
                    );
                });
            });
            // Settings are only read.
            let Some(g) = lay.slots[c][k] else { continue };
            let at = lay.record(g);
            let written = b.bin32(BinOp::And, l(writes), bit);
            b.if_else(
                l(written),
                |b| {
                    // A part the entity lacks starts from its declared values.
                    let absent = b.un(UnOp::Eqz, ValTy::I32, l(has));
                    b.if_(l(absent), |b| {
                        let enc = b.call_fn(
                            &encode_name(self.mod_id, part),
                            vec![l(frame)],
                            &[ValTy::I32, ValTy::I32],
                        );
                        b.assign(ptr, Expr::Op(l(enc[0])));
                        b.assign(len, Expr::Op(l(enc[1])));
                    });
                    b.store(MemTy::I32, l(ctx), at, l(has));
                    b.store(MemTy::I32, l(ctx), at + 4, l(ptr));
                    b.store(MemTy::I32, l(ctx), at + 8, l(len));
                },
                |b| {
                    // Not written back: read only, or not read at all.
                    b.if_else(
                        l(wanted),
                        |b| b.store(MemTy::I32, l(ctx), at, i32c(READ_ONLY)),
                        |b| b.store(MemTy::I32, l(ctx), at, i32c(UNREAD)),
                    );
                },
            );
        }
        failure?;
        b.store(MemTy::I32, l(ctx), ctx_offset(c as u16), l(frame));
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`FLUSH`], or with `own` [`BLOCK_CLOSE`]: only the server's own parts.
    fn flush_fn(
        &self,
        m: &mut Module,
        lay: &Layout,
        frames: &[Frame<'_>],
        name: &str,
        own: bool,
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
            if lay.slots[c].iter().all(Option::is_none) {
                continue;
            }
            let frame = b.load(MemTy::I32, l(ctx), ctx_offset(c as u16));
            b.if_(l(frame), |b| {
                for (k, part) in fr.parts.iter().enumerate() {
                    let Some(g) = lay.slots[c][k] else { continue };
                    if own && !servers_own(part) {
                        continue;
                    }
                    let at = lay.record(g);
                    let has = b.load(MemTy::I32, l(ctx), at);
                    // A part the run only read, or did not read, is not its to
                    // write back.
                    let kept = b.bin32(BinOp::GeU, l(has), i32c(UNREAD));
                    let tracked = b.un(UnOp::Eqz, ValTy::I32, l(kept));
                    let mut inner = Ok(());
                    b.if_(l(tracked), |b| {
                        let ptr = b.load(MemTy::I32, l(ctx), at + 4);
                        let len = b.load(MemTy::I32, l(ctx), at + 8);
                        let enc = b.call_fn(
                            &encode_name(self.mod_id, part),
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
                            i64c(type_id(&part.key(self.mod_id)) as i64),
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
                    let state = b.load(MemTy::I32, l(ctx), at);
                    let read = b.bin32(BinOp::Ne, l(state), i32c(UNREAD));
                    let mut inner = Ok(());
                    b.if_(l(read), |b| {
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
                                &decode_name(self.mod_id, part),
                                vec![l(ptr), l(len), l(frame)],
                                &[],
                            );
                            // What a part the run writes back now starts from.
                            let written = b.bin32(BinOp::Ne, l(state), i32c(READ_ONLY));
                            b.if_(l(written), |b| {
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
            if !frames[c].parts.is_empty() {
                b.call_fn(
                    &load_name(c),
                    vec![
                        l(ctx),
                        i32c(touch.loads[c] as i32),
                        i32c(touch.writes[c] as i32),
                    ],
                    &[],
                );
            }
        }
        ctx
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
