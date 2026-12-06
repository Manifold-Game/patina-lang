//! Postcard codecs as PIR, generated from the host's payload schemas
//! (docs/compiler-architecture.md, "Payload codecs from schemas"): varints, skipping
//! any schema type (so an event batch can be walked past the events no handler
//! wants), and a component part's encoder and decoder over the state frame.

use std::collections::{BTreeMap, BTreeSet};

use patina_host::schema::{Payload, Prim, Schemas, Ty as STy, TypeDef};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{FrameLayout, Stored, stored};
use patina_ir::{BinOp, Function, Inst, Local, MemTy, Operand, UnOp, ValTy, runtime};
use patina_sema::{ComponentSig, Ty};

use crate::decls::Part;

pub const VARINT_READ: &str = "patina.pc.varint_read";
/// [`VARINT_READ`] written out a byte at a time: what the decoder of a part that
/// holds a map calls ([`varint_read_rows`]).
pub const VARINT_READ_ROWS: &str = "patina.pc.varint_read_rows";
pub const VARINT_WRITE: &str = "patina.pc.varint_write";
/// `patina.pc.unknown()`: the host sent a kind of value this compiler's host
/// description does not have; say so, then the run fails.
pub const UNKNOWN: &str = "patina.pc.unknown";

/// [`UNKNOWN`]: `reason` is the text's data and length.
pub fn unknown_fn(reason: (Operand, Operand)) -> Function {
    let mut b = FnBuilder::new(UNKNOWN, vec![], vec![]);
    b.call_fn(crate::glue_ext::FAIL_HERE, vec![reason.0, reason.1], &[]);
    b.emit(Inst::Trap);
    b.finish()
}

/// `varint_read(p) -> (value, next)`.
pub fn varint_read() -> Function {
    let mut b = FnBuilder::new(VARINT_READ, vec![ValTy::I32], vec![ValTy::I64, ValTy::I32]);
    let p = b.param(0);
    let v = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    let shift = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    b.loop_(|b| {
        let byte = b.load(MemTy::U8, l(p), 0);
        b.assign(
            p,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)),
        );
        let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
        let low64 = b.un(UnOp::ExtendU, ValTy::I32, l(low));
        let part = b.bin64(BinOp::Shl, l(low64), l(shift));
        b.assign(
            v,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)),
        );
        b.assign(
            shift,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I64, l(shift), i64c(7)),
        );
        // A `u64` is at most ten bytes: bytes that never end one are not followed
        // through memory.
        let high = b.bin32(BinOp::And, l(byte), i32c(0x80));
        let more = b.bin32(BinOp::Ne, l(high), i32c(0));
        let room = b.bin64(BinOp::LtS, l(shift), i64c(70));
        let on = b.bin32(BinOp::And, l(more), l(room));
        b.emit(Inst::BrIf(l(on), 0));
        b.emit(Inst::Br(1));
    });
    b.ret(vec![l(v), l(p)]);
    b.finish()
}

/// [`VARINT_READ_ROWS`]: [`varint_read`] with no loop, each of the ten bytes a
/// `u64` may take read at its own offset, the value given back at the byte that
/// ends it. A map is read whole at every run of its component, a row's ids and
/// moments are many bytes each, and a loop's own bookkeeping was most of a byte's
/// cost; a part with no map keeps the smaller loop.
pub fn varint_read_rows() -> Function {
    let mut b = FnBuilder::new(
        VARINT_READ_ROWS,
        vec![ValTy::I32],
        vec![ValTy::I64, ValTy::I32],
    );
    let p = b.param(0);
    let v = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    for k in 0..10u32 {
        let byte = b.load(MemTy::U8, l(p), k);
        let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
        let low64 = b.un(UnOp::ExtendU, ValTy::I32, l(low));
        let part = match k {
            0 => low64,
            _ => b.bin64(BinOp::Shl, l(low64), i64c(7 * i64::from(k))),
        };
        b.assign(
            v,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I64, l(v), l(part)),
        );
        // A `u64` is at most ten bytes: the tenth ends it whatever it says.
        if k < 9 {
            let high = b.bin32(BinOp::And, l(byte), i32c(0x80));
            let last = b.un(UnOp::Eqz, ValTy::I32, l(high));
            b.if_(l(last), |b| {
                let next = b.bin32(BinOp::Add, l(p), i32c(k as i32 + 1));
                b.ret(vec![l(v), l(next)]);
            });
        }
    }
    let next = b.bin32(BinOp::Add, l(p), i32c(10));
    b.ret(vec![l(v), l(next)]);
    b.finish()
}

/// Each call of `from` in `body`, the nested ones too, made a call of `to`.
pub fn rename_calls(body: &mut [Inst], from: &str, to: &str) {
    for inst in body {
        match inst {
            Inst::Call {
                callee: patina_ir::Callee::Func(name),
                ..
            } if name == from => *name = to.to_string(),
            Inst::Block(list) | Inst::Loop(list) => rename_calls(list, from, to),
            Inst::If {
                then, otherwise, ..
            } => {
                rename_calls(then, from, to);
                rename_calls(otherwise, from, to);
            }
            _ => {}
        }
    }
}

/// `varint_write(p, value) -> next`.
pub fn varint_write() -> Function {
    let mut b = FnBuilder::new(VARINT_WRITE, vec![ValTy::I32, ValTy::I64], vec![ValTy::I32]);
    let (p, v) = (b.param(0), b.param(1));
    b.loop_(|b| {
        let low = b.bin64(BinOp::And, l(v), i64c(0x7f));
        let byte = b.un(UnOp::Wrap, ValTy::I64, l(low));
        b.assign(
            v,
            patina_ir::Expr::Bin(BinOp::ShrU, ValTy::I64, l(v), i64c(7)),
        );
        let more = b.bin64(BinOp::Ne, l(v), i64c(0));
        b.if_else(
            l(more),
            |b| {
                let marked = b.bin32(BinOp::Or, l(byte), i32c(0x80));
                b.store(MemTy::U8, l(p), 0, l(marked));
                b.assign(
                    p,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)),
                );
                // Round the loop again (the `if` is depth 0, the loop 1).
                b.emit(Inst::Br(1));
            },
            |b| {
                b.store(MemTy::U8, l(p), 0, l(byte));
                b.assign(
                    p,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)),
                );
                // Leave the loop's block.
                b.emit(Inst::Br(2));
            },
        );
    });
    b.ret(vec![l(p)]);
    b.finish()
}

/// Read a varint at `p` (advancing it) into a new local.
pub fn read_varint(b: &mut FnBuilder, p: Local) -> Local {
    let r = b.call_fn(VARINT_READ, vec![l(p)], &[ValTy::I64, ValTy::I32]);
    b.assign(p, patina_ir::Expr::Op(l(r[1])));
    r[0]
}

/// The same, as an `i32`.
pub fn read_varint32(b: &mut FnBuilder, p: Local) -> Local {
    let v = read_varint(b, p);
    b.un(UnOp::Wrap, ValTy::I64, l(v))
}

fn advance(b: &mut FnBuilder, p: Local, by: Operand) {
    b.assign(p, patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), by));
}

/// Generates `skip` functions for schema types, each `(p) -> next`.
pub struct Skips<'s> {
    schemas: &'s Schemas,
    pub wanted: BTreeSet<String>,
    pub done: BTreeSet<String>,
    /// An enum walked only for some of its variants, by index: the ones the mod
    /// declares it hears (`HostEvent`). Any other is unknown, so the engine adding
    /// a variant moves no mod's bytes.
    pub only: BTreeMap<String, BTreeSet<u32>>,
}

pub fn skip_name(ty: &str) -> String {
    format!("patina.pc.skip.{ty}")
}

impl<'s> Skips<'s> {
    pub fn new(schemas: &'s Schemas) -> Self {
        Skips {
            schemas,
            wanted: BTreeSet::new(),
            done: BTreeSet::new(),
            only: BTreeMap::new(),
        }
    }

    /// Advance `p` past one value of `ty`.
    pub fn skip(&mut self, b: &mut FnBuilder, ty: &STy, p: Local) {
        match ty {
            STy::Prim(prim) => match prim {
                Prim::U8 | Prim::I8 | Prim::Bool => advance(b, p, i32c(1)),
                Prim::F32 => advance(b, p, i32c(4)),
                Prim::F64 => advance(b, p, i32c(8)),
                Prim::String | Prim::Bytes => {
                    let n = read_varint32(b, p);
                    advance(b, p, l(n));
                }
                _ => {
                    read_varint(b, p);
                }
            },
            STy::List(elem) => {
                let n = read_varint32(b, p);
                if **elem == STy::Prim(Prim::U8) {
                    advance(b, p, l(n));
                } else {
                    self.repeat(b, l(n), |s, b| s.skip(b, elem, p));
                }
            }
            STy::Map(k, v) => {
                let n = read_varint32(b, p);
                self.repeat(b, l(n), |s, b| {
                    s.skip(b, k, p);
                    s.skip(b, v, p);
                });
            }
            STy::Option(inner) => {
                let tag = b.load(MemTy::U8, l(p), 0);
                advance(b, p, i32c(1));
                b.if_(l(tag), |b| self.skip(b, inner, p));
            }
            STy::Tuple(items) => {
                for t in items {
                    self.skip(b, t, p);
                }
            }
            STy::Array(elem, len) => {
                if **elem == STy::Prim(Prim::U8) {
                    advance(b, p, i32c(*len as i32));
                } else {
                    for _ in 0..*len {
                        self.skip(b, elem, p);
                    }
                }
            }
            STy::Ref(name) => {
                self.wanted.insert(name.clone());
                let r = b.call_fn(&skip_name(name), vec![l(p)], &[ValTy::I32]);
                b.assign(p, patina_ir::Expr::Op(l(r[0])));
            }
        }
    }

    fn repeat(
        &mut self,
        b: &mut FnBuilder,
        n: Operand,
        body: impl FnOnce(&mut Self, &mut FnBuilder),
    ) {
        let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        let mut body = Some(body);
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), n.clone());
            b.emit(Inst::BrIf(l(done), 1));
            (body.take().expect("once"))(self, b);
            b.assign(
                i,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
            );
            b.emit(Inst::Br(0));
        });
    }

    /// Skip a payload of an enum variant.
    pub fn skip_payload(&mut self, b: &mut FnBuilder, payload: &Payload, p: Local) {
        match payload {
            Payload::Unit => {}
            Payload::Tuple(items) => {
                for t in items {
                    self.skip(b, t, p);
                }
            }
            Payload::Struct(fields) => {
                for f in fields {
                    self.skip(b, &f.ty, p);
                }
            }
        }
    }

    /// The function for named type `name`.
    fn function(&mut self, name: &str) -> Result<Function, String> {
        let def = self.schemas.get(name)?.clone();
        let mut b = FnBuilder::new(skip_name(name), vec![ValTy::I32], vec![ValTy::I32]);
        let p = b.param(0);
        match def {
            TypeDef::Struct(fields) => {
                for f in &fields {
                    self.skip(&mut b, &f.ty, p);
                }
            }
            TypeDef::TupleStruct(items) => {
                for t in &items {
                    self.skip(&mut b, t, p);
                }
            }
            TypeDef::Enum(variants) => {
                let d = read_varint32(&mut b, p);
                let only = self.only.get(name).cloned();
                for v in variants
                    .iter()
                    .filter(|v| only.as_ref().is_none_or(|o| o.contains(&v.index)))
                {
                    let is = b.bin32(BinOp::Eq, l(d), i32c(v.index as i32));
                    b.if_(l(is), |b| {
                        self.skip_payload(b, &v.payload, p);
                        b.ret(vec![l(p)]);
                    });
                }
                // A variant the schema does not know: the payload cannot be walked.
                // The run fails, saying so.
                b.call_fn(UNKNOWN, vec![], &[]);
                b.emit(Inst::Trap);
            }
        }
        b.ret(vec![l(p)]);
        Ok(b.finish())
    }

    /// Every skip function asked for so far, and the ones they ask for.
    pub fn finish(mut self) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        while let Some(name) = self
            .wanted
            .iter()
            .find(|n| !self.done.contains(*n))
            .cloned()
        {
            self.done.insert(name.clone());
            out.push(self.function(&name)?);
        }
        Ok(out)
    }
}

/// `decode.<part>(bytes, len, frame)`: a part's fields into the frame's slots.
/// An amount's mirror is a `U64`: a plain varint, no zigzag.
///
/// `patina.codec.short(key, len)`: fail the run saying the engine's bytes for the
/// part `key` are shorter than its declared fields. One sentence for the module,
/// with the part's key put in when a run fails.
pub const SHORT: &str = "patina.codec.short";

/// [`SHORT`], with the sentence's two halves (each a text's data and length).
pub fn short_fn(before: (Operand, Operand), after: (Operand, Operand)) -> Function {
    let mut b = FnBuilder::new(SHORT, vec![ValTy::I32, ValTy::I32], vec![]);
    b.call_fn(
        crate::glue_ext::FAIL_JOINED,
        vec![
            before.0,
            before.1,
            l(b.param(0)),
            l(b.param(1)),
            after.0,
            after.1,
        ],
        &[],
    );
    b.ret(vec![]);
    b.finish()
}

/// The bytes are the engine's, and must hold every declared field: bytes that end
/// early fail the run naming the part `short` (its key's data and length), where reading on
/// would take whatever follows in memory for the missing fields. Longer bytes are
/// fine: what follows the declared fields is not ours to read.
///
/// `keep_ids`: a settings part's assets are kept as their dense ids, each made its
/// key when code first reads it ([`patina_ir::ASSET_SETTING`], criterion 4's C05),
/// not all of them whenever any setting is read.
pub fn part_decoder(
    name: &str,
    c: &ComponentSig,
    part: &Part,
    frame: &FrameLayout,
    asset_glue: &dyn Fn(Ty) -> Option<String>,
    short: (Operand, Operand),
    keep_ids: bool,
) -> Function {
    let keep_ids = keep_ids && part.settings;
    let mark = i32c(patina_ir::ASSET_ID_MARK);
    let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32, ValTy::I32], vec![]);
    let (p, f) = (b.param(0), b.param(2));
    let end = b.bin32(BinOp::Add, l(b.param(0)), l(b.param(1)));
    // After each field: has the reading run past the end?
    let within = |b: &mut FnBuilder, p: Local| {
        let past = b.bin32(BinOp::LtU, l(end), l(p));
        b.if_(l(past), |b| {
            b.call_fn(SHORT, vec![short.0.clone(), short.1.clone()], &[]);
        });
    };
    for &i in &part.vars {
        // The field before this one was all there.
        within(&mut b, p);
        let slot = frame.slots[part.slot(c, i)];
        let (_, ty, _) = part.member(c, i);
        // A placed thing a setting points at: the engine's entity reference, this
        // session's handle and then the lasting id; code keeps the id [M1].
        if part.settings && c.settings[i].placed {
            read_varint(&mut b, p);
            let id = read_varint(&mut b, p);
            b.store(MemTy::I64, l(f), slot.offset, l(id));
            continue;
        }
        // An asset setting holds a dense id: its key comes from the host, when code
        // reads it (`keep_ids`) or now.
        if let Some(glue) = asset_glue(ty) {
            let id = read_varint32(&mut b, p);
            if keep_ids {
                b.store(MemTy::I32, l(f), slot.offset, l(id));
                b.store(MemTy::I32, l(f), slot.offset + 4, mark.clone());
                continue;
            }
            let key = b.call_fn(&glue, vec![l(id)], &[ValTy::I32, ValTy::I32]);
            // No key: the declared default stays.
            b.if_(l(key[1]), |b| {
                b.store(MemTy::I32, l(f), slot.offset, l(key[0]));
                b.store(MemTy::I32, l(f), slot.offset + 4, l(key[1]));
            });
            continue;
        }
        if let Ty::Amount(_) = ty {
            let v = read_varint(&mut b, p);
            b.store(MemTy::I64, l(f), slot.offset, l(v));
            continue;
        }
        if let Ty::Map(kv) = ty {
            decode_map(&mut b, *kv, p, f, slot.offset);
            continue;
        }
        if let Ty::List(item) = ty {
            let glue = asset_glue(*item);
            if keep_ids && glue.is_some() {
                decode_id_list(&mut b, p, f, slot.offset);
            } else {
                decode_list(&mut b, *item, glue, p, f, slot.offset);
            }
            continue;
        }
        // An asset that may be missing: whether it is there, then its dense id,
        // whose key the host gives (the engine's `Option(AssetRef)`) [rung 13]. Its
        // cells are the tag, the key's data and its length.
        if let Ty::Opt(inner) = ty
            && let Some(glue) = asset_glue(*inner)
        {
            use patina_ir::frame::SLOT;
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(&mut b, p, i32c(1));
            for k in 0..3 {
                b.store(MemTy::I32, l(f), slot.offset + SLOT * k, i32c(0));
            }
            if keep_ids {
                b.if_(l(tag), |b| {
                    let id = read_varint32(b, p);
                    b.store(MemTy::I32, l(f), slot.offset, i32c(1));
                    b.store(MemTy::I32, l(f), slot.offset + SLOT, l(id));
                    b.store(MemTy::I32, l(f), slot.offset + 2 * SLOT, mark.clone());
                });
                continue;
            }
            b.if_(l(tag), |b| {
                let id = read_varint32(b, p);
                let key = b.call_fn(&glue, vec![l(id)], &[ValTy::I32, ValTy::I32]);
                // No key: none.
                b.if_(l(key[1]), |b| {
                    b.store(MemTy::I32, l(f), slot.offset, i32c(1));
                    b.store(MemTy::I32, l(f), slot.offset + SLOT, l(key[0]));
                    b.store(MemTy::I32, l(f), slot.offset + 2 * SLOT, l(key[1]));
                });
            });
            continue;
        }
        // A place, a struct, an optional that says whether it is there, an
        // optional enum, an optional of a niche a screen reads: the cell format.
        if part.in_cells(ty) {
            let mut k = 0;
            decode_cells(&mut b, ty, p, f, slot.offset, &mut k);
            continue;
        }
        match stored(ty) {
            Stored::Cells(_) => unreachable!("cells travel in the cell format"),
            Stored::I64 => {
                let u = read_varint(&mut b, p);
                // zigzag: (u >> 1) ^ -(u & 1)
                let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                let low = b.bin64(BinOp::And, l(u), i64c(1));
                let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
                let v = b.bin64(BinOp::Xor, l(half), l(neg));
                b.store(MemTy::I64, l(f), slot.offset, l(v));
            }
            Stored::F64 => {
                let v = b.load(MemTy::F64, l(p), 0);
                advance(&mut b, p, i32c(8));
                b.store(MemTy::F64, l(f), slot.offset, l(v));
            }
            Stored::I32 if ty == Ty::Bool => {
                let v = b.load(MemTy::U8, l(p), 0);
                advance(&mut b, p, i32c(1));
                b.store(MemTy::I32, l(f), slot.offset, l(v));
            }
            Stored::I32 => {
                let v = read_varint32(&mut b, p);
                b.store(MemTy::I32, l(f), slot.offset, l(v));
            }
            Stored::Bytes => {
                let n = read_varint32(&mut b, p);
                // A length that runs past the end is not a text to keep.
                let room = b.bin32(BinOp::Sub, l(end), l(p));
                let over = b.bin32(BinOp::LtU, l(room), l(n));
                b.if_(l(over), |b| {
                    b.call_fn(SHORT, vec![short.0.clone(), short.1.clone()], &[]);
                });
                b.store(MemTy::I32, l(f), slot.offset, l(p));
                b.store(MemTy::I32, l(f), slot.offset + 4, l(n));
                advance(&mut b, p, l(n));
            }
        }
    }
    within(&mut b, p);
    b.ret(vec![]);
    b.finish()
}

/// `encode.<part>(frame) -> (bytes, len)`.
/// `too_many`: for each list var of the part, the words that fail a run whose list
/// is longer than the engine keeps [lang-core-2].
pub fn part_encoder(
    name: &str,
    c: &ComponentSig,
    part: &Part,
    frame: &FrameLayout,
    too_many: &[(usize, (Operand, Operand))],
) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
    let f = b.param(0);
    // The most the fields can take: ten bytes an int, eight a float, five an enum
    // case, one a bool, five and the bytes a string.
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    for &i in &part.vars {
        let slot = frame.slots[part.slot(c, i)];
        let (_, ty, _) = part.member(c, i);
        let add = match stored(ty) {
            _ if matches!(ty, Ty::Map(_)) => {
                let Ty::Map(kv) = ty else { unreachable!() };
                l(map_size(&mut b, *kv, f, slot.offset))
            }
            // A list kept in a var: its count, then each item [lang-core-2].
            _ if matches!(ty, Ty::List(_)) => {
                let Ty::List(item) = ty else { unreachable!() };
                let rows = b.load(MemTy::I32, l(f), slot.offset);
                let n = b.load(MemTy::I32, l(f), slot.offset + 4);
                l(rows_size(&mut b, *item, rows, n))
            }
            // Text that may be missing: its tag, its length and its bytes, its
            // length in its third cell (lang-core-1).
            Stored::Cells(n) if matches!(ty, Ty::Opt(t) if patina_ir::frame::text_like(*t)) => {
                let len = b.load(MemTy::I32, l(f), slot.offset + 2 * patina_ir::frame::SLOT);
                l(b.bin32(BinOp::Add, l(len), i32c(11 * n as i32 + 2)))
            }
            // A tag or a value per cell, at most ten bytes each.
            Stored::Cells(n) => i32c(11 * n as i32 + 2),
            // An optional enum: its tag and its case.
            _ if part.in_cells(ty) => i32c(13),
            Stored::I64 => i32c(10),
            Stored::F64 => i32c(8),
            Stored::I32 => i32c(5),
            Stored::Bytes => {
                let n = b.load(MemTy::I32, l(f), slot.offset + 4);
                l(b.bin32(BinOp::Add, l(n), i32c(5)))
            }
        };
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), add),
        );
    }
    let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(1)], &[ValTy::I32])[0];
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
    for &i in &part.vars {
        let slot = frame.slots[part.slot(c, i)];
        let (_, ty, _) = part.member(c, i);
        if let Ty::Amount(_) = ty {
            let v = b.load(MemTy::I64, l(f), slot.offset);
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            continue;
        }
        if let Ty::Map(kv) = ty {
            encode_map(&mut b, *kv, p, f, slot.offset);
            continue;
        }
        if let Ty::List(item) = ty {
            let rows = b.load(MemTy::I32, l(f), slot.offset);
            let n = b.load(MemTy::I32, l(f), slot.offset + 4);
            let words = too_many
                .iter()
                .find(|(v, _)| *v == i)
                .map(|(_, w)| w.clone());
            encode_rows(&mut b, *item, p, rows, n, words);
            continue;
        }
        if part.in_cells(ty) {
            let mut k = 0;
            encode_cells(&mut b, ty, p, f, slot.offset, &mut k);
            continue;
        }
        match stored(ty) {
            Stored::Cells(_) => unreachable!("cells travel in the cell format"),
            Stored::I64 => {
                let v = b.load(MemTy::I64, l(f), slot.offset);
                let shl = b.bin64(BinOp::Shl, l(v), i64c(1));
                let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
                let z = b.bin64(BinOp::Xor, l(shl), l(sign));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(z)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            }
            Stored::F64 => {
                let v = b.load(MemTy::F64, l(f), slot.offset);
                b.store(MemTy::F64, l(p), 0, l(v));
                advance(&mut b, p, i32c(8));
            }
            Stored::I32 if ty == Ty::Bool => {
                let v = b.load(MemTy::I32, l(f), slot.offset);
                b.store(MemTy::U8, l(p), 0, l(v));
                advance(&mut b, p, i32c(1));
            }
            Stored::I32 => {
                let v = b.load(MemTy::I32, l(f), slot.offset);
                let v64 = b.un(UnOp::ExtendU, ValTy::I32, l(v));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v64)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            }
            Stored::Bytes => {
                let ptr = b.load(MemTy::I32, l(f), slot.offset);
                let n = b.load(MemTy::I32, l(f), slot.offset + 4);
                let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
                b.emit(Inst::Copy {
                    dst: l(p),
                    src: l(ptr),
                    len: l(n),
                });
                advance(&mut b, p, l(n));
            }
        }
    }
    let len = b.bin32(BinOp::Sub, l(p), l(buf));
    b.ret(vec![l(buf), l(len)]);
    b.finish()
}

/// The memory type of one cell of a flat value.
fn cell_mem(t: ValTy) -> MemTy {
    match t {
        ValTy::I32 => MemTy::I32,
        ValTy::I64 => MemTy::I64,
        _ => MemTy::F64,
    }
}

/// An `i64` as a zigzag varint at `p`, advancing it.
pub(crate) fn write_zigzag(b: &mut FnBuilder, p: Local, v: Local) {
    let shl = b.bin64(BinOp::Shl, l(v), i64c(1));
    let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
    let z = b.bin64(BinOp::Xor, l(shl), l(sign));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(z)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
}

/// A list setting's items from the engine's `List`, into rows in this run's
/// memory as a list's are: each item's flat values eight bytes apart
/// ([`patina_ir::lower::list_stride`]). An asset is held as its dense id and
/// turned back into its key through `glue`, as an asset setting's is, its
/// pointer and length in two cells [T3]. The slot holds where the rows are and
/// how many.
pub fn decode_list(
    b: &mut FnBuilder,
    item: Ty,
    glue: Option<String>,
    p: Local,
    f: Local,
    offset: u32,
) {
    if glue.is_none() {
        let (rows, n) = decode_rows_of(b, item, p);
        b.store(MemTy::I32, l(f), offset, l(rows));
        b.store(MemTy::I32, l(f), offset + 4, l(n));
        return;
    }
    let stride = patina_ir::lower::list_stride(item) as i32;
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        if let Some(glue) = &glue {
            let id = read_varint32(b, p);
            let key = b.call_fn(glue, vec![l(id)], &[ValTy::I32, ValTy::I32]);
            b.store(MemTy::I32, l(row), 0, l(key[0]));
            b.store(MemTy::I32, l(row), patina_ir::frame::SLOT, l(key[1]));
        }
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    b.store(MemTy::I32, l(f), offset, l(rows));
    b.store(MemTy::I32, l(f), offset + 4, l(n));
}

/// A list setting of assets kept as their dense ids (criterion 4's C05): each row's
/// first cell the id, and the count marked with [`patina_ir::ASSET_ID_MARK`], until
/// code reads the list ([`asset_setting_fn`] writes each row's two cells).
fn decode_id_list(b: &mut FnBuilder, p: Local, f: Local, offset: u32) {
    use patina_ir::frame::SLOT;
    let stride = 2 * SLOT as i32;
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let end = b.bin32(BinOp::Add, l(rows), l(bytes));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(row), l(end));
        b.emit(Inst::BrIf(l(done), 1));
        let id = read_varint32(b, p);
        b.store(MemTy::I32, l(row), 0, l(id));
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.emit(Inst::Br(0));
    });
    let marked = b.bin32(BinOp::Or, l(n), i32c(patina_ir::ASSET_ID_MARK));
    b.store(MemTy::I32, l(f), offset, l(rows));
    b.store(MemTy::I32, l(f), offset + 4, l(marked));
}

/// [`patina_ir::ASSET_SETTING`]`<form>.<host type>(frame, offset)`: the asset setting
/// at `offset` in `frame`, kept as its dense id, made its key through `glue` and left
/// so in the frame (criterion 4's C05). Lowering calls it only while the slot says it
/// is still an id. `form` is `key`, `opt` or `list`, as the decoder kept it. A key
/// `glue` doesn't give (a kind only the server knows, asked outside `server { }`,
/// which no code reads: the checker refuses it) is empty text, or none.
pub fn asset_setting_fn(name: &str, form: &str, glue: &str) -> Function {
    use patina_ir::frame::SLOT;
    let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32], vec![]);
    let at = b.bin32(BinOp::Add, l(b.param(0)), l(b.param(1)));
    let pair = [ValTy::I32, ValTy::I32];
    match form {
        "key" => {
            let id = b.load(MemTy::I32, l(at), 0);
            let key = b.call_fn(glue, vec![l(id)], &pair);
            b.store(MemTy::I32, l(at), 0, l(key[0]));
            b.store(MemTy::I32, l(at), 4, l(key[1]));
        }
        "opt" => {
            let id = b.load(MemTy::I32, l(at), SLOT);
            let key = b.call_fn(glue, vec![l(id)], &pair);
            let none = b.un(UnOp::Eqz, ValTy::I32, l(key[1]));
            b.if_(l(none), |b| b.store(MemTy::I32, l(at), 0, i32c(0)));
            b.store(MemTy::I32, l(at), SLOT, l(key[0]));
            b.store(MemTy::I32, l(at), 2 * SLOT, l(key[1]));
        }
        _ => {
            let stride = 2 * SLOT as i32;
            let rows = b.load(MemTy::I32, l(at), 0);
            let n = b.load(MemTy::I32, l(at), 4);
            let n = b.bin32(BinOp::And, l(n), i32c(i32::MAX));
            let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
            let end = b.bin32(BinOp::Add, l(rows), l(bytes));
            let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(row), l(end));
                b.emit(Inst::BrIf(l(done), 1));
                let id = b.load(MemTy::I32, l(row), 0);
                let key = b.call_fn(glue, vec![l(id)], &pair);
                b.store(MemTy::I32, l(row), 0, l(key[0]));
                b.store(MemTy::I32, l(row), SLOT, l(key[1]));
                b.assign(
                    row,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
                );
                b.emit(Inst::Br(0));
            });
            b.store(MemTy::I32, l(at), 4, l(n));
        }
    }
    b.ret(vec![]);
    b.finish()
}

/// A list's rows from the engine's `List`: its count, then each item into a row
/// of its own, as a list keeps its items (eight bytes a flat value, an entity's
/// row as wide as a thing's). An entity that is gone drops out of the list: its
/// row is not kept, and the list is one shorter [T3, dec:682; lang-core-2]. Gives
/// where the rows are and how many.
pub fn decode_rows_of(b: &mut FnBuilder, item: Ty, p: Local) -> (Local, Local) {
    decode_rows_of_as(b, item, p, TraitValues::Bytes)
}

/// [`decode_rows_of`], its items' trait values kept as `traits` says.
pub fn decode_rows_of_as(
    b: &mut FnBuilder,
    item: Ty,
    p: Local,
    traits: TraitValues,
) -> (Local, Local) {
    let stride = patina_ir::lower::list_stride(item) as i32;
    let n = read_varint32(b, p);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let rows = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let kept = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        decode_cells_as(b, item, p, row, 0, &mut k, traits);
        let keep = if matches!(item, Ty::Entity | Ty::Thing(_)) {
            let handle = b.load(MemTy::I64, l(row), 0);
            b.bin64(BinOp::Ne, l(handle), i64c(patina_ir::lower::task_rt::GONE))
        } else {
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(1)))
        };
        b.if_(l(keep), |b| {
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            );
            b.assign(
                kept,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)),
            );
        });
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    (rows, kept)
}

/// A list's items written as the engine's `List`: its count, then each item
/// [lang-core-2]. More than the engine keeps (`MAX_LIST_LEN`, 65,536) fails the
/// run, naming the var.
pub fn encode_rows(
    b: &mut FnBuilder,
    item: Ty,
    p: Local,
    rows: Local,
    n: Local,
    too_many: Option<(Operand, Operand)>,
) {
    if let Some((ptr, len)) = too_many {
        let over = b.bin32(BinOp::GtS, l(n), i32c(MOST_ITEMS));
        b.if_(l(over), |b| {
            b.call_fn(crate::glue_ext::FAIL_HERE, vec![ptr, len], &[]);
            b.emit(Inst::Trap);
        });
    }
    let stride = patina_ir::lower::list_stride(item) as i32;
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        encode_cells(b, item, p, row, 0, &mut k);
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
}

/// Whether a value of type `ty` holds a list or a map: its size is its rows'.
fn holds_rows(ty: Ty) -> bool {
    match ty {
        Ty::List(_) | Ty::Map(_) => true,
        Ty::Opt(t) => holds_rows(*t),
        Ty::Struct(s) => s.fields.iter().any(|(_, t)| holds_rows(*t)),
        _ => false,
    }
}

/// A map's rows, as a record, a list or a map holds one: its count, then each
/// entry's key and value, into rows of their own after a header that says they were
/// not decoded from a part (the map is written whole) [A5; lang-core-2]. An empty
/// map is no rows.
pub fn decode_nested_map(b: &mut FnBuilder, (key, value): (Ty, Ty), p: Local) -> (Local, Local) {
    decode_nested_map_as(b, (key, value), p, TraitValues::Bytes)
}

/// [`decode_nested_map`], its entries' trait values kept as `traits` says.
pub fn decode_nested_map_as(
    b: &mut FnBuilder,
    (key, value): (Ty, Ty),
    p: Local,
    traits: TraitValues,
) -> (Local, Local) {
    use patina_ir::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let n = read_varint32(b, p);
    let rows = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let some = b.bin32(BinOp::Ne, l(n), i32c(0));
    b.if_(l(some), |b| {
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
        let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
        let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
        b.store(MemTy::I32, l(base), CAP_AT, l(n));
        b.store(MemTy::I32, l(base), READ_AT, i32c(0));
        b.store(MemTy::I32, l(base), LOW_AT, i32c(0));
        b.store(MemTy::I32, l(base), TABLE_AT, i32c(0));
        b.store(MemTy::I64, l(base), INDEX_AT, i64c(0));
        let first = b.bin32(BinOp::Add, l(base), i32c(HEADER));
        b.assign(rows, patina_ir::Expr::Op(l(first)));
        let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(first)));
        let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            if matches!(key, Ty::Enum(_)) {
                b.store(MemTy::I64, l(row), 0, i64c(0));
            }
            let mut k = 0;
            decode_cells_as(b, key, p, row, 0, &mut k, traits);
            decode_cells_as(b, value, p, row, 0, &mut k, traits);
            // An entry whose entity key or thing value is gone drops out [A5;
            // lang-core-4].
            let drops = gone_cells((key, value));
            if !drops.is_empty() {
                let gone = row_gone(b, row, &drops);
                b.if_(l(gone), |b| {
                    b.assign(
                        row,
                        patina_ir::Expr::Bin(BinOp::Sub, ValTy::I32, l(row), i32c(stride)),
                    );
                    b.assign(
                        n,
                        patina_ir::Expr::Bin(BinOp::Sub, ValTy::I32, l(n), i32c(1)),
                    );
                    b.assign(
                        i,
                        patina_ir::Expr::Bin(BinOp::Sub, ValTy::I32, l(i), i32c(1)),
                    );
                });
            }
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            );
            b.assign(
                i,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
            );
            b.emit(Inst::Br(0));
        });
    });
    (rows, n)
}

/// [`decode_nested_map`]'s other half: the count, then each entry.
pub fn encode_nested_map(
    b: &mut FnBuilder,
    (key, value): (Ty, Ty),
    p: Local,
    rows: Local,
    n: Local,
) {
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        encode_cells(b, key, p, row, 0, &mut k);
        encode_cells(b, value, p, row, 0, &mut k);
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
}

/// The most bytes a map's `n` rows take as the engine's list: five for the count,
/// then each entry's key and value ([`cells_size`]) [lang-core-2].
pub fn map_rows_size(b: &mut FnBuilder, (key, value): (Ty, Ty), rows: Local, n: Local) -> Local {
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(5)));
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        let a = cells_size(b, key, row, 0, &mut k);
        let c = cells_size(b, value, row, 0, &mut k);
        let both = b.bin32(BinOp::Add, l(a), l(c));
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(both)),
        );
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    size
}

/// The most items a kept list or map holds: the engine's `MAX_LIST_LEN`.
pub const MOST_ITEMS: i32 = 65_536;

/// The most bytes `n` rows of `item`s take as the engine's `List`: five for the
/// count, then each item's ([`cells_size`]) [lang-core-2].
pub fn rows_size(b: &mut FnBuilder, item: Ty, rows: Local, n: Local) -> Local {
    let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(5)));
    let stride = patina_ir::lower::list_stride(item) as i32;
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        let one = cells_size(b, item, row, 0, &mut k);
        b.assign(
            size,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(one)),
        );
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    size
}

/// The most bytes the value of type `ty` in the cells of `f` from cell `*k` of the
/// slot at `offset` takes in [`encode_cells`]' format, advancing `k`: eleven a cell,
/// a string's bytes and five, a list's items [lang-core-2].
pub fn cells_size(b: &mut FnBuilder, ty: Ty, f: Local, offset: u32, k: &mut u32) -> Local {
    use patina_ir::frame::SLOT;
    let at = |k: u32| offset + SLOT * k;
    match ty {
        t if patina_ir::frame::text_like(t) => {
            let len = b.load(MemTy::I32, l(f), at(*k + 1));
            *k += 2;
            b.bin32(BinOp::Add, l(len), i32c(5))
        }
        Ty::List(item) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            *k += 2;
            rows_size(b, *item, rows, n)
        }
        Ty::Map(kv) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            *k += 2;
            map_rows_size(b, *kv, rows, n)
        }
        Ty::Struct(s) => {
            let size = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
            for (_, t) in &s.fields {
                let one = cells_size(b, *t, f, offset, k);
                b.assign(
                    size,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(one)),
                );
            }
            size
        }
        Ty::Opt(t) if !t.has_niche() && *t != Ty::Entity => {
            *k += 1;
            let inner = cells_size(b, *t, f, offset, k);
            b.bin32(BinOp::Add, l(inner), i32c(1))
        }
        // A data file's time, as its text: at most [`crate::data_time::MOST`].
        Ty::Time if crate::data_time::on() => {
            *k += 1;
            b.set(
                ValTy::I32,
                patina_ir::Expr::Op(i32c(crate::data_time::MOST)),
            )
        }
        other => {
            let cells = patina_ir::lower::flat(other).len() as u32;
            *k += cells;
            b.set(ValTy::I32, patina_ir::Expr::Op(i32c(11 * cells as i32 + 2)))
        }
    }
}

/// A map's rows from the engine's `List` of `{ key, value }` records, in the order
/// they were added, into fixed-stride rows in this run's memory: the key, then the
/// value's cells, as [`patina_ir::maps`] reads them [A5]. The var's slot holds
/// where they are and how many.
pub fn decode_map(b: &mut FnBuilder, (key, value): (Ty, Ty), p: Local, f: Local, offset: u32) {
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let n = read_varint32(b, p);
    // An empty map is no rows, as a map nothing was ever put in: nothing to make,
    // and nothing to write back but its count (rows and count, eight bytes, in one
    // store).
    let none = b.un(UnOp::Eqz, ValTy::I32, l(n));
    b.if_else(
        l(none),
        |b| b.store(MemTy::I64, l(f), offset, patina_ir::build::i64c(0)),
        |b| decode_rows(b, stride, (key, value), n, p, f, offset),
    );
}

/// Where in a map's row an entity is that drops the entry out when it is gone: an
/// entity key's cell, and a thing value's first cell [A5; lang-core-4]. None for any
/// other map: its rows are read as they are.
fn gone_cells((key, value): (Ty, Ty)) -> Vec<u32> {
    let mut at = Vec::new();
    if matches!(key, Ty::Entity) {
        at.push(0);
    }
    if matches!(value, Ty::Thing(_)) {
        at.push(patina_ir::lower::key_width(key));
    }
    at
}

/// Whether the row at `row` names an entity that is gone, at any of `at`.
fn row_gone(b: &mut FnBuilder, row: Local, at: &[u32]) -> Local {
    let gone = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    for off in at {
        let handle = b.load(MemTy::I64, l(row), *off);
        let is = b.bin64(BinOp::Eq, l(handle), i64c(patina_ir::lower::task_rt::GONE));
        b.assign(
            gone,
            patina_ir::Expr::Bin(BinOp::Or, ValTy::I32, l(gone), l(is)),
        );
    }
    gone
}

/// [`decode_map`]'s `n` rows, `n` more than none.
fn decode_rows(
    b: &mut FnBuilder,
    stride: i32,
    (key, value): (Ty, Ty),
    n: Local,
    p: Local,
    f: Local,
    offset: u32,
) {
    use patina_ir::maps::{CAP_AT, HEADER, INDEX_AT, LOW_AT, READ_AT, TABLE_AT};
    // The rows, after their header: room for as many as there are, no loop reading
    // them, none changed, and where each row's bytes are, so that writing the map
    // back copies the rows a run did not change ([`patina_ir::maps`]).
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(stride));
    let size = b.bin32(BinOp::Add, l(bytes), i32c(HEADER));
    let base = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    let ends = b.bin32(BinOp::Add, l(n), i32c(1));
    let ends = b.bin32(BinOp::Mul, l(ends), i32c(4));
    let table = b.call_fn(runtime::ALLOC, vec![l(ends), i32c(4)], &[ValTy::I32])[0];
    b.store(MemTy::I32, l(base), CAP_AT, l(n));
    b.store(MemTy::I32, l(base), READ_AT, i32c(0));
    b.store(MemTy::I32, l(base), LOW_AT, l(n));
    b.store(MemTy::I32, l(base), TABLE_AT, l(table));
    // No index yet, and no lookup has looked at a row ([`patina_ir::maps`]): the two
    // fields, eight bytes, in one store.
    b.store(MemTy::I64, l(base), INDEX_AT, patina_ir::build::i64c(0));
    let rows = b.bin32(BinOp::Add, l(base), i32c(HEADER));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let mark = b.set(ValTy::I32, patina_ir::Expr::Op(l(table)));
    // An entry whose entity key or thing value is gone drops out [A5; lang-core-4]:
    // the rows from the first one dropped are written back anew.
    let drops = gone_cells((key, value));
    let kept = (!drops.is_empty()).then(|| b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0))));
    b.loop_(|b| {
        b.store(MemTy::I32, l(mark), 0, l(p));
        b.assign(
            mark,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(mark), i32c(4)),
        );
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        // An enum's case is a whole int in a key's row: its other bytes are 0
        // [lang-core-2].
        if matches!(key, Ty::Enum(_)) {
            b.store(MemTy::I64, l(row), 0, patina_ir::build::i64c(0));
        }
        decode_cells(b, key, p, row, 0, &mut k);
        decode_cells(b, value, p, row, 0, &mut k);
        match kept {
            Some(kept) => {
                let gone = row_gone(b, row, &drops);
                b.if_else(
                    l(gone),
                    |b| {
                        let low = b.load(MemTy::I32, l(base), LOW_AT);
                        let below = b.bin32(BinOp::LtS, l(kept), l(low));
                        b.if_(l(below), |b| b.store(MemTy::I32, l(base), LOW_AT, l(kept)));
                    },
                    |b| {
                        b.assign(
                            row,
                            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
                        );
                        b.assign(
                            kept,
                            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(kept), i32c(1)),
                        );
                    },
                );
            }
            None => b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            ),
        }
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
    b.store(MemTy::I32, l(f), offset, l(rows));
    b.store(MemTy::I32, l(f), offset + 4, l(kept.unwrap_or(n)));
}

/// The most bytes a map's rows take as the engine's list: ten an int key, eleven
/// a cell, and the bytes of a string key and of a stack's kind.
fn map_size(b: &mut FnBuilder, (key, value): (Ty, Ty), f: Local, offset: u32) -> Local {
    // A value that holds a list or a map: each row's own size [lang-core-2].
    if holds_rows(value) {
        let rows = b.load(MemTy::I32, l(f), offset);
        let n = b.load(MemTy::I32, l(f), offset + 4);
        return map_rows_size(b, (key, value), rows, n);
    }
    let n = b.load(MemTy::I32, l(f), offset + 4);
    let flat = patina_ir::lower::flat;
    let key_bytes = match key {
        Ty::Int => 10,
        other => 11 * flat(other).len() as i32,
    };
    let cells = flat(value).len() as i32;
    let per = b.bin32(BinOp::Mul, l(n), i32c(key_bytes + 11 * cells));
    let size = b.bin32(BinOp::Add, l(per), i32c(5));
    let kw = patina_ir::lower::key_width(key);
    // Text in the row: a string key's length, a stack's kind's, and each string's
    // in the value.
    let lens: Vec<u32> = (key == Ty::Str)
        .then_some(8)
        .into_iter()
        .chain(stack_kind(value).map(|at| kw + 8 * (at as u32 + 2)))
        .chain(
            strings_in(value)
                .into_iter()
                .map(|at| kw + 8 * (at as u32 + 1)),
        )
        .collect();
    if !lens.is_empty() {
        let stride = patina_ir::lower::map_stride(key, value) as i32;
        let rows = b.load(MemTy::I32, l(f), offset);
        let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
        let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            for at in &lens {
                let len = b.load(MemTy::I32, l(row), *at);
                b.assign(
                    size,
                    patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(size), l(len)),
                );
            }
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
            );
            b.assign(
                i,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
            );
            b.emit(Inst::Br(0));
        });
    }
    size
}

/// Where each string is among a value's flat values: a string itself, or a struct's
/// string fields [rung 13, after stage 6].
fn strings_in(ty: Ty) -> Vec<usize> {
    match ty {
        Ty::Str => vec![0],
        Ty::Struct(s) => {
            let mut at = 0;
            let mut out = Vec::new();
            for (_, t) in &s.fields {
                if *t == Ty::Str {
                    out.push(at);
                }
                at += patina_ir::lower::flat(*t).len();
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Where a stack is among a value's flat values, when the value holds one.
fn stack_kind(ty: Ty) -> Option<usize> {
    match ty {
        Ty::Host(h) if h.repr == patina_sema::Repr::Stack => Some(0),
        Ty::Struct(s) => {
            let mut at = 0;
            for (_, t) in &s.fields {
                if let Some(o) = stack_kind(*t) {
                    return Some(at + o);
                }
                at += patina_ir::lower::flat(*t).len();
            }
            None
        }
        _ => None,
    }
}

/// A map's rows as the engine's `List` of `{ key, value }` records [A5].
pub fn encode_map(b: &mut FnBuilder, (key, value): (Ty, Ty), p: Local, f: Local, offset: u32) {
    use patina_ir::maps::{HEADER, LOW_AT, TABLE_AT};
    let stride = patina_ir::lower::map_stride(key, value) as i32;
    let rows = b.load(MemTy::I32, l(f), offset);
    let n = b.load(MemTy::I32, l(f), offset + 4);
    let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
    let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
    b.assign(p, patina_ir::Expr::Op(l(next)));
    let row = b.set(ValTy::I32, patina_ir::Expr::Op(l(rows)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    // The rows before the first one the run changed are the bytes they were decoded
    // from ([`patina_ir::maps`]).
    let some = b.bin32(BinOp::Ne, l(rows), i32c(0));
    b.if_(l(some), |b| {
        let header = b.bin32(BinOp::Sub, l(rows), i32c(HEADER));
        let table = b.load(MemTy::I32, l(header), TABLE_AT);
        let low = b.load(MemTy::I32, l(header), LOW_AT);
        let decoded = b.bin32(BinOp::Ne, l(table), i32c(0));
        let kept = b.bin32(BinOp::Ne, l(low), i32c(0));
        let both = b.bin32(BinOp::And, l(decoded), l(kept));
        b.if_(l(both), |b| {
            let from = b.load(MemTy::I32, l(table), 0);
            let last = b.bin32(BinOp::Mul, l(low), i32c(4));
            let last = b.bin32(BinOp::Add, l(table), l(last));
            let to = b.load(MemTy::I32, l(last), 0);
            let len = b.bin32(BinOp::Sub, l(to), l(from));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(from),
                len: l(len),
            });
            b.assign(
                p,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(len)),
            );
            b.assign(i, patina_ir::Expr::Op(l(low)));
            let skipped = b.bin32(BinOp::Mul, l(low), i32c(stride));
            b.assign(
                row,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), l(skipped)),
            );
        });
    });
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let mut k = 0;
        encode_cells(b, key, p, row, 0, &mut k);
        encode_cells(b, value, p, row, 0, &mut k);
        b.assign(
            row,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride)),
        );
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(Inst::Br(0));
    });
}

/// Read a value of type `ty` (postcard) at `p` into the cells of `f` from cell `*k`
/// of the slot at `offset`: a place's three floats, a struct's fields in order, an
/// optional's tag byte and value, an enum's case and that case's values [A4, F1].
/// `patina.data.skip.<trait>(name, len, p) -> p`: past the fields of the struct a
/// trait field names, read as that struct (a name the mod doesn't know fails the
/// run) [Q2; rung 13].
pub const DATA_SKIP: &str = "patina.data.skip.";

/// `patina.data.bytes.<trait>(offer, cells) -> (bytes, len)`: a decoded trait
/// value's struct, by its offer among the mod's ([`patina_ir::lower::trait_offers`]),
/// as its canonical bytes again, for a call to another mod [lists-seams S3].
pub const DATA_BYTES: &str = "patina.data.bytes.";

/// [`patina_ir::TRAIT_NAMES`] for trait `t`: the names of the struct a value names,
/// today's first, as a list of strings (two cells each).
pub fn trait_names_fn(
    t: u16,
    prelude: &patina_sema::HostPrelude,
    m: &mut patina_ir::Module,
) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{t}", patina_ir::TRAIT_NAMES),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (name, len) = (b.param(0), b.param(1));
    let list = |b: &mut FnBuilder, items: &[(Operand, Operand)]| {
        let at = b.call_fn(
            runtime::ALLOC,
            vec![i32c(16 * items.len() as i32), i32c(8)],
            &[ValTy::I32],
        )[0];
        for (k, (p, n)) in items.iter().enumerate() {
            b.store(MemTy::I32, l(at), 16 * k as u32, p.clone());
            b.store(MemTy::I32, l(at), 16 * k as u32 + 8, n.clone());
        }
        b.ret(vec![l(at), i32c(items.len() as i32)]);
    };
    for (now, olds) in renames_of(t, prelude) {
        let d = m.data(now.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![l(name), l(len), Operand::Data(d), i32c(now.len() as i32)],
            &[ValTy::I32],
        )[0];
        let mut items = vec![(Operand::Data(d), i32c(now.len() as i32))];
        for old in &olds {
            let o = m.data(old.as_bytes().to_vec());
            items.push((Operand::Data(o), i32c(old.len() as i32)));
        }
        b.if_(l(eq), |b| list(b, &items));
    }
    list(&mut b, &[(l(name), l(len))]);
    b.finish()
}

/// The structs offering trait `t` that have old names: each name now, and its old
/// names newest first.
fn renames_of(t: u16, prelude: &patina_sema::HostPrelude) -> Vec<(String, Vec<String>)> {
    prelude
        .struct_were
        .iter()
        .filter(|(name, _)| {
            prelude
                .structs
                .iter()
                .any(|s| s.name == *name && s.traits.contains(&t))
        })
        .cloned()
        .collect()
}

/// How a decode keeps a trait value it meets: as its struct's bytes, which a call
/// through it works out each time, or decoded once into its offer and its struct's
/// cells, as a kept kind's rows hold them ([`patina_ir::DATA_OFFER`];
/// trait-values-in-data).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraitValues {
    Bytes,
    Decoded,
}

/// [`patina_ir::DATA_OFFER`] for trait `t`: `offers` are the mod's structs offering
/// it, in [`patina_ir::lower::trait_offers`]' order. The value's name compared with
/// each; the one it names decoded into cells of its own.
pub fn data_offer_fn(t: u16, offers: &[(String, Ty)], m: &mut patina_ir::Module) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{t}", patina_ir::DATA_OFFER),
        vec![ValTy::I32; 4],
        vec![ValTy::I32, ValTy::I32],
    );
    let (name, len, bytes, n) = (b.param(0), b.param(1), b.param(2), b.param(3));
    for (i, (sname, sty)) in offers.iter().enumerate() {
        let d = m.data(sname.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![l(name), l(len), Operand::Data(d), i32c(sname.len() as i32)],
            &[ValTy::I32],
        )[0];
        b.if_(l(eq), |b| {
            let width = patina_ir::lower::flat(*sty).len().max(1);
            let cells = b.call_fn(
                runtime::ALLOC,
                vec![i32c(8 * width as i32), i32c(8)],
                &[ValTy::I32],
            )[0];
            b.call_fn(
                &format!("{}{sname}", patina_ir::DATA_DECODE),
                vec![l(bytes), l(n), l(cells)],
                &[],
            );
            b.ret(vec![i32c(i as i32), l(cells)]);
        });
    }
    b.ret(vec![i32c(-1), i32c(0)]);
    b.finish()
}

/// [`DATA_BYTES`] for trait `t`: `offers` are the mod's structs offering it. An
/// offer it doesn't have gives no bytes.
pub fn data_bytes_fn(t: u16, offers: &[(String, Ty)]) -> Function {
    let mut b = FnBuilder::new(
        format!("{DATA_BYTES}{t}"),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (offer, cells) = (b.param(0), b.param(1));
    let _wire = crate::data_time::data_wire();
    for (i, (_, sty)) in offers.iter().enumerate() {
        let is = b.bin32(BinOp::Eq, l(offer), i32c(i as i32));
        b.if_(l(is), |b| {
            let mut k = 0;
            let size = cells_size(b, *sty, cells, 0, &mut k);
            let buf = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
            let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(buf)));
            let mut k = 0;
            encode_cells(b, *sty, p, cells, 0, &mut k);
            let n = b.bin32(BinOp::Sub, l(p), l(buf));
            b.ret(vec![l(buf), l(n)]);
        });
    }
    b.ret(vec![i32c(0), i32c(0)]);
    b.finish()
}

/// `patina.data.decode.<Struct>(bytes, len, cells)` ([`patina_ir::DATA_DECODE`]):
/// a struct's canonical bytes into its cells, one a flat value.
pub fn data_decoder(name: &str, ty: Ty) -> Function {
    let mut b = FnBuilder::new(
        format!("{}{name}", patina_ir::DATA_DECODE),
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![],
    );
    let (bytes, cells) = (b.param(0), b.param(2));
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(bytes)));
    let mut k = 0;
    let _wire = crate::data_time::data_wire();
    decode_cells(&mut b, ty, p, cells, 0, &mut k);
    b.finish()
}

/// Whether the struct name at `name` (`len` bytes) is keyed by a namespace
/// (`<namespace>::<Name>`): another mod's struct than the schema's, its fields
/// after their length as one byte list (base-lib-4 E19). The schema's own structs
/// keep their bare name, which holds no `:`.
pub fn keyed(b: &mut FnBuilder, name: Local, len: Local) -> Local {
    let found = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    b.loop_(|b| {
        let past = b.bin32(BinOp::GeS, l(i), l(len));
        b.emit(patina_ir::Inst::BrIf(l(past), 1));
        let at = b.bin32(BinOp::Add, l(name), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        let colon = b.bin32(BinOp::Eq, l(c), i32c(b':' as i32));
        b.assign(found, patina_ir::Expr::Op(l(colon)));
        b.emit(patina_ir::Inst::BrIf(l(colon), 1));
        b.assign(
            i,
            patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
        );
        b.emit(patina_ir::Inst::Br(0));
    });
    found
}

/// [`DATA_SKIP`] for trait `t`: `offers` are the mod's structs offering it. Each
/// is read into scratch cells, only to find where it ends. Another mod's struct,
/// keyed by its namespace, is stepped past by its fields' length, on an engine that
/// `delimited` them so (E19).
pub fn data_skipper(
    t: u16,
    offers: &[(String, Ty)],
    delimited: bool,
    m: &mut patina_ir::Module,
) -> Function {
    let mut b = FnBuilder::new(
        format!("{DATA_SKIP}{t}"),
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (name, nlen, start) = (b.param(0), b.param(1), b.param(2));
    let p = b.set(ValTy::I32, patina_ir::Expr::Op(l(start)));
    let _wire = crate::data_time::data_wire();
    for (sname, sty) in offers {
        let d = m.data(sname.as_bytes().to_vec());
        let eq = b.call_fn(
            runtime::STR_EQ,
            vec![l(name), l(nlen), Operand::Data(d), i32c(sname.len() as i32)],
            &[ValTy::I32],
        )[0];
        let width = patina_ir::lower::flat(*sty).len().max(1) as i32;
        b.if_(l(eq), |b| {
            let scratch = b.call_fn(
                runtime::ALLOC,
                vec![i32c(8 * width), i32c(8)],
                &[ValTy::I32],
            )[0];
            let mut k = 0;
            decode_cells(b, *sty, p, scratch, 0, &mut k);
            b.ret(vec![l(p)]);
        });
    }
    if delimited {
        let other = keyed(&mut b, name, nlen);
        b.if_(l(other), |b| {
            let n = read_varint32(b, p);
            advance(b, p, l(n));
            b.ret(vec![l(p)]);
        });
    }
    let why = "a data record holds a struct this mod doesn't know";
    let d = m.data(why.as_bytes().to_vec());
    b.call_fn(
        crate::glue_ext::FAIL_HERE,
        vec![Operand::Data(d), i32c(why.len() as i32)],
        &[],
    );
    b.ret(vec![l(p)]);
    b.finish()
}

pub fn decode_cells(b: &mut FnBuilder, ty: Ty, p: Local, f: Local, offset: u32, k: &mut u32) {
    decode_cells_as(b, ty, p, f, offset, k, TraitValues::Bytes);
}

/// [`decode_cells`], its trait values kept as `traits` says.
pub fn decode_cells_as(
    b: &mut FnBuilder,
    ty: Ty,
    p: Local,
    f: Local,
    offset: u32,
    k: &mut u32,
    traits: TraitValues,
) {
    use patina_ir::frame::SLOT;
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                decode_cells_as(b, *t, p, f, offset, k, traits);
            }
        }
        Ty::Host(h) if h.repr == patina_sema::Repr::Point => {
            for _ in 0..3 {
                let v = b.load(MemTy::F64, l(p), 0);
                advance(b, p, i32c(8));
                b.store(MemTy::F64, l(f), at(*k), l(v));
                *k += 1;
            }
        }
        // A block's place: three whole numbers, as ints are [B6; areas].
        Ty::Host(h) if h.repr == patina_sema::Repr::BlockPos => {
            for _ in 0..3 {
                decode_cells_as(b, Ty::Int, p, f, offset, k, traits);
            }
        }
        Ty::Opt(t) if t.has_niche() => {
            // `none` is the value it never takes: a tag of 0 leaves it.
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            let none = patina_ir::lower::none_of(ty);
            let start = *k;
            for (j, v) in none.into_iter().enumerate() {
                let t = patina_ir::lower::flat(*t)[j];
                b.store(cell_mem(t), l(f), at(start + j as u32), v);
            }
            let mut inner_k = start;
            b.if_(l(tag), |b| {
                decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits)
            });
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        // An entity that may not be there (the engine's `Option<EntityRef>`: a
        // handle and a lasting id, plain varints). The handle written is of the
        // run that wrote it: the entity is found again by its id, and one that is
        // gone reads as `none` [T6].
        Ty::Opt(t) if *t == Ty::Entity => {
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            for j in 0..3 {
                let (mt, zero) = if j == 0 {
                    (MemTy::I32, i32c(0))
                } else {
                    (MemTy::I64, i64c(0))
                };
                b.store(mt, l(f), at(*k + j), zero);
            }
            let start = *k;
            b.if_(l(tag), |b| {
                let stored = read_varint(b, p);
                let id = read_varint(b, p);
                let handle = b.call_fn(
                    patina_ir::lower::task_rt::VAR_FOUND,
                    vec![l(stored), l(id)],
                    &[ValTy::I64],
                )[0];
                let there = b.bin64(BinOp::Ne, l(handle), i64c(patina_ir::lower::task_rt::GONE));
                b.if_(l(there), |b| {
                    b.store(MemTy::I32, l(f), at(start), i32c(1));
                    b.store(MemTy::I64, l(f), at(start + 1), l(handle));
                    b.store(MemTy::I64, l(f), at(start + 2), l(id));
                });
            });
            *k = start + 3;
        }
        // A thing that may be missing: `none` too when its entity is gone
        // (dec:1446-1452) [C19; lang-core-2].
        Ty::Opt(t) if matches!(*t, Ty::Thing(_)) => {
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            b.store(MemTy::I32, l(f), at(*k), l(tag));
            let tag_at = *k;
            *k += 1;
            let start = *k;
            for j in 0..6 {
                b.store(MemTy::I64, l(f), at(start + j), i64c(0));
            }
            b.if_(l(tag), |b| {
                let mut inner_k = start;
                decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits);
                let handle = b.load(MemTy::I64, l(f), at(start));
                let gone = b.bin64(BinOp::Eq, l(handle), i64c(patina_ir::lower::task_rt::GONE));
                b.if_(l(gone), |b| b.store(MemTy::I32, l(f), at(tag_at), i32c(0)));
            });
            *k = start + 6;
        }
        // A thing by its lasting form: its case (an entity's or a block's), its
        // offer, then the entity (found again as an entity var's is, [`GONE`] when
        // it is gone) or the cell. Its six values: handle, offer, the entity's id or
        // the world's halves, `x` and `y` in one, `z` with bit 32 for a cell
        // [C19; lang-core-2].
        //
        // [`GONE`]: patina_ir::lower::task_rt::GONE
        Ty::Thing(_) => {
            let case = read_varint32(b, p);
            let offer = read_varint(b, p);
            for j in 0..6 {
                b.store(MemTy::I64, l(f), at(*k + j), i64c(0));
            }
            b.store(MemTy::I64, l(f), at(*k + 1), l(offer));
            let start = *k;
            let entity = b.bin32(BinOp::Eq, l(case), i32c(0));
            b.if_else(
                l(entity),
                |b| {
                    let stored = read_varint(b, p);
                    let id = read_varint(b, p);
                    let handle = b.call_fn(
                        patina_ir::lower::task_rt::VAR_FOUND,
                        vec![l(stored), l(id)],
                        &[ValTy::I64],
                    )[0];
                    b.store(MemTy::I64, l(f), at(start), l(handle));
                    b.store(MemTy::I64, l(f), at(start + 2), l(id));
                },
                |b| {
                    let hi = read_varint(b, p);
                    let lo = read_varint(b, p);
                    b.store(MemTy::I64, l(f), at(start + 2), l(hi));
                    b.store(MemTy::I64, l(f), at(start + 3), l(lo));
                    let low32 = |b: &mut FnBuilder| {
                        let u = read_varint(b, p);
                        let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
                        let bit = b.bin64(BinOp::And, l(u), i64c(1));
                        let neg = b.bin64(BinOp::Sub, i64c(0), l(bit));
                        let v = b.bin64(BinOp::Xor, l(half), l(neg));
                        b.bin64(BinOp::And, l(v), i64c(0xffff_ffff))
                    };
                    let x = low32(b);
                    let y = low32(b);
                    let z = low32(b);
                    let y = b.bin64(BinOp::Shl, l(y), i64c(32));
                    let xy = b.bin64(BinOp::Or, l(x), l(y));
                    let zc = b.bin64(BinOp::Or, l(z), i64c(1 << 32));
                    b.store(MemTy::I64, l(f), at(start + 4), l(xy));
                    b.store(MemTy::I64, l(f), at(start + 5), l(zc));
                },
            );
            *k += 6;
        }
        Ty::Opt(t) => {
            let tag = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            b.store(MemTy::I32, l(f), at(*k), l(tag));
            *k += 1;
            let start = *k;
            // Missing: zeros.
            for (j, vt) in patina_ir::lower::flat(*t).into_iter().enumerate() {
                let zero = match vt {
                    ValTy::I32 => i32c(0),
                    ValTy::I64 => i64c(0),
                    _ => Operand::F64(0),
                };
                b.store(cell_mem(vt), l(f), at(start + j as u32), zero);
            }
            let mut inner_k = start;
            b.if_(l(tag), |b| {
                decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits)
            });
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        Ty::Payload(pl) => {
            let case = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(case));
            *k += 1;
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: u32 = fields
                    .iter()
                    .map(|(_, t)| patina_ir::lower::flat(*t).len() as u32)
                    .sum();
                let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                let mut inner_k = start;
                b.if_(l(is), |b| {
                    for (_, t) in fields {
                        decode_cells_as(b, *t, p, f, offset, &mut inner_k, traits);
                    }
                });
                *k = start + width;
            }
        }
        // A moment is milliseconds, an `I64` [A8].
        // A team (a placed thing) is its lasting id, an int [lang-core-2]; a time of
        // day is coded as an int too [lang-core-3].
        t if matches!(t, Ty::Int | Ty::Task | Ty::Moment | Ty::TimeOfDay)
            || matches!(t, Ty::Host(h) if matches!(h.repr, patina_sema::Repr::Placed | patina_sema::Repr::Handle)) =>
        {
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            let v = b.bin64(BinOp::Xor, l(half), l(neg));
            b.store(MemTy::I64, l(f), at(*k), l(v));
            *k += 1;
        }
        // A player is kept as their id, `{ hi, lo }`: where they are connected and
        // their body are found when code needs them (0 until then) [A5].
        Ty::Player => {
            b.store(MemTy::I64, l(f), at(*k), i64c(0));
            for j in [1, 2] {
                let half = read_varint(b, p);
                b.store(MemTy::I64, l(f), at(*k + j), l(half));
            }
            b.store(MemTy::I64, l(f), at(*k + 3), i64c(0));
            b.store(MemTy::I64, l(f), at(*k + 4), i64c(0));
            *k += 5;
        }
        // Coins in a row: they are in the entry's cell, and the row's field is 0;
        // the run holds nothing of them [A5, A6].
        Ty::Amount(_) => {
            read_varint(b, p);
            b.store(MemTy::I32, l(f), at(*k), i32c(0));
            *k += 1;
        }
        // A stack in a row is what it shows, `{ kind, count }`: the stack itself is
        // in the entry's cell, so the row holds no held value [A5, A6].
        Ty::Host(h) if h.repr == patina_sema::Repr::Stack => {
            b.store(MemTy::I32, l(f), at(*k), i32c(0));
            let n = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k + 1), l(p));
            b.store(MemTy::I32, l(f), at(*k + 2), l(n));
            advance(b, p, l(n));
            let u = read_varint(b, p);
            let half = b.bin64(BinOp::ShrU, l(u), i64c(1));
            let low = b.bin64(BinOp::And, l(u), i64c(1));
            let neg = b.bin64(BinOp::Sub, i64c(0), l(low));
            let v = b.bin64(BinOp::Xor, l(half), l(neg));
            b.store(MemTy::I64, l(f), at(*k + 3), l(v));
            *k += 4;
        }
        // A list a data record holds: its items in memory, each as a list keeps
        // its items (eight bytes a flat value), and how many [Q2; rung 13]; a
        // gone entity's row dropped [lang-core-2].
        Ty::List(item) => {
            let (base, n) = decode_rows_of_as(b, *item, p, traits);
            b.store(MemTy::I32, l(f), at(*k), l(base));
            b.store(MemTy::I32, l(f), at(*k + 1), l(n));
            *k += 2;
        }
        // A map a record, a list or a map holds: its rows, read whole [A5;
        // lang-core-2].
        Ty::Map(kv) => {
            let (rows, n) = decode_nested_map_as(b, *kv, p, traits);
            b.store(MemTy::I32, l(f), at(*k), l(rows));
            b.store(MemTy::I32, l(f), at(*k + 1), l(n));
            *k += 2;
        }
        // An entity a list holds (the engine's `EntityRef`: a handle and a lasting
        // id): found again as an entity var's is, [`GONE`] when it is gone, which
        // [`decode_rows_of`] drops [lang-core-2].
        //
        // [`GONE`]: patina_ir::lower::task_rt::GONE
        Ty::Entity => {
            let stored = read_varint(b, p);
            let id = read_varint(b, p);
            let handle = b.call_fn(
                patina_ir::lower::task_rt::VAR_FOUND,
                vec![l(stored), l(id)],
                &[ValTy::I64],
            )[0];
            b.store(MemTy::I64, l(f), at(*k), l(handle));
            b.store(MemTy::I64, l(f), at(*k + 1), l(id));
            *k += 2;
        }
        // Any struct offering a trait: its name, then where its fields' bytes are
        // and how many, found by the trait's skip function (`patina.data.skip.<t>`).
        Ty::Trait(t) => {
            let nlen = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(p));
            b.store(MemTy::I32, l(f), at(*k + 1), l(nlen));
            let name = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
            advance(b, p, l(nlen));
            let start = b.set(ValTy::I32, patina_ir::Expr::Op(l(p)));
            let next = b.call_fn(
                &format!("{}{t}", DATA_SKIP),
                vec![l(name), l(nlen), l(p)],
                &[ValTy::I32],
            )[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            let len = b.bin32(BinOp::Sub, l(p), l(start));
            b.store(MemTy::I32, l(f), at(*k + 2), l(start));
            b.store(MemTy::I32, l(f), at(*k + 3), l(len));
            // A kept data row's: decoded now, once a revision, into its offer and
            // its struct's cells (`-(offer + 1)` in the length cell), so a call
            // through it neither compares names nor decodes [trait-values-in-data].
            // A name the mod doesn't know stays bytes: its call fails in words.
            if traits == TraitValues::Decoded {
                let r = b.call_fn(
                    &format!("{}{t}", patina_ir::DATA_OFFER),
                    vec![l(name), l(nlen), l(start), l(len)],
                    &[ValTy::I32, ValTy::I32],
                );
                let known = b.bin32(BinOp::GeS, l(r[0]), i32c(0));
                b.if_(l(known), |b| {
                    let mark = b.bin32(BinOp::Sub, i32c(-1), l(r[0]));
                    b.store(MemTy::I32, l(f), at(*k + 2), l(r[1]));
                    b.store(MemTy::I32, l(f), at(*k + 3), l(mark));
                });
            }
            *k += 4;
        }
        // Text or a key, in a cell format (an optional setting's): where its bytes
        // are in what was read, and how many [rung 13].
        t if patina_ir::frame::text_like(t) => {
            let n = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(p));
            b.store(MemTy::I32, l(f), at(*k + 1), l(n));
            advance(b, p, l(n));
            *k += 2;
        }
        Ty::Bool => {
            let v = b.load(MemTy::U8, l(p), 0);
            advance(b, p, i32c(1));
            b.store(MemTy::I32, l(f), at(*k), l(v));
            *k += 1;
        }
        Ty::Enum(_) => {
            let v = read_varint32(b, p);
            b.store(MemTy::I32, l(f), at(*k), l(v));
            *k += 1;
        }
        // A data file's time: its text, read as a time [R8-5].
        Ty::Time if crate::data_time::on() => {
            let n = read_varint32(b, p);
            let v = b.call_fn(crate::data_time::READ, vec![l(p), l(n)], &[ValTy::F64])[0];
            advance(b, p, l(n));
            b.store(MemTy::F64, l(f), at(*k), l(v));
            *k += 1;
        }
        t if t.is_floating() => {
            let v = b.load(MemTy::F64, l(p), 0);
            advance(b, p, i32c(8));
            b.store(MemTy::F64, l(f), at(*k), l(v));
            *k += 1;
        }
        // Not kept in cells (the checker refuses such fields).
        _ => *k += patina_ir::lower::flat(ty).len() as u32,
    }
}

/// Write the value of type `ty` in the cells of `f` from cell `*k` of the slot at
/// `offset` at `p` (postcard), advancing `p`: [`decode_cells`]'s other half.
pub fn encode_cells(b: &mut FnBuilder, ty: Ty, p: Local, f: Local, offset: u32, k: &mut u32) {
    use patina_ir::frame::SLOT;
    let at = |k: u32| offset + SLOT * k;
    match ty {
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                encode_cells(b, *t, p, f, offset, k);
            }
        }
        Ty::Host(h) if h.repr == patina_sema::Repr::Point => {
            for _ in 0..3 {
                let v = b.load(MemTy::F64, l(f), at(*k));
                b.store(MemTy::F64, l(p), 0, l(v));
                advance(b, p, i32c(8));
                *k += 1;
            }
        }
        // A block's place: three whole numbers, as ints are [B6; areas].
        Ty::Host(h) if h.repr == patina_sema::Repr::BlockPos => {
            for _ in 0..3 {
                encode_cells(b, Ty::Int, p, f, offset, k);
            }
        }
        Ty::Opt(t) if t.has_niche() => {
            // There unless it holds the value its type never takes.
            let first = patina_ir::lower::flat(*t)[0];
            let none = patina_ir::lower::none_of(ty)[0].clone();
            let v = b.load(cell_mem(first), l(f), at(*k));
            let there = match first {
                ValTy::I64 => b.bin64(BinOp::Ne, l(v), none),
                _ => b.bin32(BinOp::Ne, l(v), none),
            };
            b.store(MemTy::U8, l(p), 0, l(there));
            advance(b, p, i32c(1));
            let start = *k;
            let mut inner_k = start;
            b.if_(l(there), |b| {
                encode_cells(b, *t, p, f, offset, &mut inner_k)
            });
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        Ty::Opt(t) => {
            let tag = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            b.store(MemTy::U8, l(p), 0, l(tag));
            advance(b, p, i32c(1));
            let start = *k;
            let mut inner_k = start;
            b.if_(l(tag), |b| encode_cells(b, *t, p, f, offset, &mut inner_k));
            *k = start + patina_ir::lower::flat(*t).len() as u32;
        }
        Ty::Payload(pl) => {
            let case = b.load(MemTy::I32, l(f), at(*k));
            *k += 1;
            let c64 = b.un(UnOp::ExtendU, ValTy::I32, l(case));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(c64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                let start = *k;
                let width: u32 = fields
                    .iter()
                    .map(|(_, t)| patina_ir::lower::flat(*t).len() as u32)
                    .sum();
                let is = b.bin32(BinOp::Eq, l(case), i32c(ci as i32));
                let mut inner_k = start;
                b.if_(l(is), |b| {
                    for (_, t) in fields {
                        encode_cells(b, *t, p, f, offset, &mut inner_k);
                    }
                });
                *k = start + width;
            }
        }
        // A list a record or a list holds: its count, then each item [lang-core-2].
        Ty::List(item) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            encode_rows(b, *item, p, rows, n, None);
            *k += 2;
        }
        // A thing by its lasting form ([`decode_cells`]' other half) [C19;
        // lang-core-2].
        Ty::Thing(_) => {
            let start = *k;
            let write = |b: &mut FnBuilder, v: Local| {
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            };
            let zc = b.load(MemTy::I64, l(f), at(start + 5));
            let flag = b.bin64(BinOp::ShrU, l(zc), i64c(32));
            let cell = b.bin64(BinOp::Ne, l(flag), i64c(0));
            let offer = b.load(MemTy::I64, l(f), at(start + 1));
            b.if_else(
                l(cell),
                |b| {
                    let one = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(1)));
                    write(b, one);
                    write(b, offer);
                    let hi = b.load(MemTy::I64, l(f), at(start + 2));
                    write(b, hi);
                    let lo = b.load(MemTy::I64, l(f), at(start + 3));
                    write(b, lo);
                    let xy = b.load(MemTy::I64, l(f), at(start + 4));
                    let x = b.un(UnOp::Wrap, ValTy::I64, l(xy));
                    let x = b.un(UnOp::ExtendS, ValTy::I32, l(x));
                    write_zigzag(b, p, x);
                    let y = b.bin64(BinOp::ShrU, l(xy), i64c(32));
                    let y = b.un(UnOp::Wrap, ValTy::I64, l(y));
                    let y = b.un(UnOp::ExtendS, ValTy::I32, l(y));
                    write_zigzag(b, p, y);
                    let z = b.un(UnOp::Wrap, ValTy::I64, l(zc));
                    let z = b.un(UnOp::ExtendS, ValTy::I32, l(z));
                    write_zigzag(b, p, z);
                },
                |b| {
                    let zero = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
                    write(b, zero);
                    write(b, offer);
                    let handle = b.load(MemTy::I64, l(f), at(start));
                    let kept = b.call_fn(
                        patina_ir::lower::task_rt::VAR_KEPT,
                        vec![l(handle)],
                        &[ValTy::I64],
                    )[0];
                    write(b, kept);
                    let id = b.load(MemTy::I64, l(f), at(start + 2));
                    write(b, id);
                },
            );
            *k += 6;
        }
        // A map a record, a list or a map holds: its count, then each entry's key
        // and value, written whole [A5; lang-core-2].
        Ty::Map(kv) => {
            let rows = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            encode_nested_map(b, *kv, p, rows, n);
            *k += 2;
        }
        // An `EntityRef`: the handle (for an entity spawned in this run, the mark
        // that says so) and the lasting id, plain varints.
        Ty::Entity => {
            let handle = b.load(MemTy::I64, l(f), at(*k));
            let kept = b.call_fn(
                patina_ir::lower::task_rt::VAR_KEPT,
                vec![l(handle)],
                &[ValTy::I64],
            )[0];
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(kept)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            let id = b.load(MemTy::I64, l(f), at(*k + 1));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(id)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            *k += 2;
        }
        // A team (a placed thing) is its lasting id, an int [lang-core-2]; a time of
        // day is coded as an int too [lang-core-3].
        t if matches!(t, Ty::Int | Ty::Task | Ty::Moment | Ty::TimeOfDay)
            || matches!(t, Ty::Host(h) if matches!(h.repr, patina_sema::Repr::Placed | patina_sema::Repr::Handle)) =>
        {
            let v = b.load(MemTy::I64, l(f), at(*k));
            write_zigzag(b, p, v);
            *k += 1;
        }
        Ty::Amount(_) => {
            let next = b.call_fn(VARINT_WRITE, vec![l(p), i64c(0)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            *k += 1;
        }
        Ty::Player => {
            for j in [1, 2] {
                let half = b.load(MemTy::I64, l(f), at(*k + j));
                let next = b.call_fn(VARINT_WRITE, vec![l(p), l(half)], &[ValTy::I32])[0];
                b.assign(p, patina_ir::Expr::Op(l(next)));
            }
            *k += 5;
        }
        Ty::Host(h) if h.repr == patina_sema::Repr::Stack => {
            let ptr = b.load(MemTy::I32, l(f), at(*k + 1));
            let n = b.load(MemTy::I32, l(f), at(*k + 2));
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(ptr),
                len: l(n),
            });
            advance(b, p, l(n));
            let count = b.load(MemTy::I64, l(f), at(*k + 3));
            write_zigzag(b, p, count);
            *k += 4;
        }
        t if patina_ir::frame::text_like(t) => {
            let ptr = b.load(MemTy::I32, l(f), at(*k));
            let n = b.load(MemTy::I32, l(f), at(*k + 1));
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(n));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(ptr),
                len: l(n),
            });
            advance(b, p, l(n));
            *k += 2;
        }
        Ty::Bool => {
            let v = b.load(MemTy::I32, l(f), at(*k));
            b.store(MemTy::U8, l(p), 0, l(v));
            advance(b, p, i32c(1));
            *k += 1;
        }
        Ty::Enum(_) => {
            let v = b.load(MemTy::I32, l(f), at(*k));
            let v64 = b.un(UnOp::ExtendU, ValTy::I32, l(v));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(v64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            *k += 1;
        }
        // A data file's time: as a file writes one, its text [R8-5].
        Ty::Time if crate::data_time::on() => {
            let v = b.load(MemTy::F64, l(f), at(*k));
            let text = b.call_fn(
                crate::data_time::WRITE,
                vec![l(v)],
                &[ValTy::I32, ValTy::I32],
            );
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, l(text[1]));
            let next = b.call_fn(VARINT_WRITE, vec![l(p), l(n64)], &[ValTy::I32])[0];
            b.assign(p, patina_ir::Expr::Op(l(next)));
            b.emit(Inst::Copy {
                dst: l(p),
                src: l(text[0]),
                len: l(text[1]),
            });
            advance(b, p, l(text[1]));
            *k += 1;
        }
        t if t.is_floating() => {
            let v = b.load(MemTy::F64, l(f), at(*k));
            b.store(MemTy::F64, l(p), 0, l(v));
            advance(b, p, i32c(8));
            *k += 1;
        }
        _ => *k += patina_ir::lower::flat(ty).len() as u32,
    }
}
