//! The vars a persist modifier marks (the toy's `saved var`), kept in the host's
//! store between the host's own runs (`guest.persist`).
//!
//! The host names two functions of its WIT: `load: func(key: string) ->
//! option<list<u8>>` and `save: func(key: string, value: list<u8>)`. Each var is
//! kept under its own key, its unit's name and its own (`Counter.best`,
//! [`guest::key`]), as bytes the host keeps without reading them: the var as a
//! unit's state keeps it ([`crate::state`]), the format's name, then one record of
//! the var's name, its saved type and its value. So a store keeps any value a
//! unit's state keeps that means the same when the host starts again
//! ([`patina_sema::limits::kept_in_store`]), and a var reads what another build kept
//! as a unit's state carries it ([`crate::carry`]): a value of its own type as it
//! was, a whole number into a `float`, a `T` into a `T?`, a struct field by field
//! and an enum by its case's name, and anything else not at all (it starts at its
//! starting value).
//!
//! A var is loaded when a module's first run makes its frame, and saved after each
//! run. Beside each unit's vars the store keeps the version they were kept at
//! (`Counter--version`, [`super::releases::version_key`]), as one record of a whole
//! number.
//!
//! A host reads none of the bytes, but one that kept whole numbers before (the toy,
//! whose store's members also keep them for scripts) turns one into the bytes a var
//! loads with [`whole_number`], and back with [`whole_number_of`]; [`describe`]
//! says a plain value in words.

use patina_host::description::GuestPersist;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::{BinOp, Callee, Function, Local, MemTy, Module, Operand, ValTy, runtime};
use patina_sema::{HostPrelude, Ty, UnitSig};
use patina_wasm::abi::{CoreSig, Layouts};
use wit_parser::{Resolve, Type, TypeDefKind};

use super::guest;
use crate::abi::shape::{def, unalias};
use crate::{carry, state};

/// `patina.persist.load(key, key_len) -> (some, bytes, len)`: what the host's store
/// keeps under the key.
pub const LOAD: &str = "patina.persist.load";
/// `patina.persist.save(key, key_len, bytes, len)`: the bytes kept under the key.
pub const SAVE: &str = "patina.persist.save";

/// The host's two functions that keep persisted vars, as the module imports them
/// (`guest.persist`), checked when the host loads.
#[derive(Clone, Debug)]
pub struct Persist {
    /// `load: func(key: string) -> option<list<u8>>`.
    pub load: CoreSig,
    /// `save: func(key: string, value: list<u8>)`.
    pub save: CoreSig,
    /// Where the list is in the load's `option<list<u8>>`.
    pub payload: u32,
}

impl Persist {
    /// The host's imports the module calls.
    pub(super) fn imports(&self) -> Vec<patina_ir::Import> {
        vec![self.load.import(), self.save.import()]
    }
}

/// `guest.persist`'s functions, each checked to be what its role needs.
pub(super) fn calls(
    resolve: &Resolve,
    layouts: &Layouts,
    p: &GuestPersist,
    version: &str,
) -> Result<Persist, String> {
    let (load_iface, load_fn) = super::load::function_of(&p.load, version)?;
    let (save_iface, save_fn) = super::load::function_of(&p.save, version)?;
    let load = patina_wasm::abi::function(resolve, &load_iface, &load_fn)
        .map_err(|e| format!("host.json: `guest.persist.load` names `{}`: {e}", p.load))?;
    let save = patina_wasm::abi::function(resolve, &save_iface, &save_fn)
        .map_err(|e| format!("host.json: `guest.persist.save` names `{}`: {e}", p.save))?;
    let bytes = |t: &Type| matches!(def(resolve, t), Some(TypeDefKind::List(e)) if unalias(resolve, e) == Type::U8);
    let keyed =
        |ps: &[wit_parser::Param]| !ps.is_empty() && unalias(resolve, &ps[0].ty) == Type::String;
    let gives = load.result.as_ref().and_then(|t| match def(resolve, t) {
        Some(TypeDefKind::Option(inner)) => Some(*inner),
        _ => None,
    });
    let payload = match gives {
        Some(inner) if load.params.len() == 1 && keyed(&load.params) && bytes(&inner) => {
            layouts.payload_offset(wit_parser::Int::U8, [None, Some(&inner)])
        }
        _ => {
            return Err(format!(
                "host.json: `guest.persist.load` names `{}`, which must be \
                 `func(key: string) -> option<list<u8>>`",
                p.load
            ));
        }
    };
    if !(save.params.len() == 2 && keyed(&save.params) && bytes(&save.params[1].ty))
        || save.result.is_some()
    {
        return Err(format!(
            "host.json: `guest.persist.save` names `{}`, which must be \
             `func(key: string, value: list<u8>)`",
            p.save
        ));
    }
    Ok(Persist {
        load: patina_wasm::abi::import_sig(resolve, &load_iface, &load_fn)?,
        save: patina_wasm::abi::import_sig(resolve, &save_iface, &save_fn)?,
        payload,
    })
}

/// That every persisted var of the mod is one the host keeps.
pub(super) fn check(
    units: &[UnitSig],
    persist: Option<&Persist>,
    ledger: bool,
) -> Result<(), String> {
    for c in units {
        for v in c.vars.iter().filter(|v| v.persist) {
            match persist {
                None => {
                    return Err(format!(
                        "`{}` is persisted, and this host keeps no vars (`host.json` names no `guest.persist`)",
                        guest::key(c, &v.name)
                    ));
                }
                Some(_) if !patina_sema::limits::kept_in_store(v.ty, ledger) => {
                    return Err(format!(
                        "`{}` is persisted, and this host's store can't keep a `{}`",
                        guest::key(c, &v.name),
                        v.ty
                    ));
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

/// [`LOAD`] and [`SAVE`]: the host's imports called the canonical ABI's way.
pub(super) fn glue(p: &Persist) -> [Function; 2] {
    let mut b = FnBuilder::new(LOAD, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32; 3]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(16), i32c(8)], &[ValTy::I32])[0];
    let args = vec![l(b.param(0)), l(b.param(1)), l(area)];
    b.call(
        Callee::Import {
            module: p.load.module.clone(),
            name: p.load.name.clone(),
        },
        args,
        &[],
    );
    let some = b.load(MemTy::U8, l(area), 0);
    let bytes = b.load(MemTy::I32, l(area), p.payload);
    let len = b.load(MemTy::I32, l(area), p.payload + 4);
    b.ret(vec![l(some), l(bytes), l(len)]);
    let load = b.finish();

    let mut b = FnBuilder::new(SAVE, vec![ValTy::I32; 4], vec![]);
    let args = (0..4).map(|i| l(b.param(i))).collect();
    b.call(
        Callee::Import {
            module: p.save.module.clone(),
            name: p.save.name.clone(),
        },
        args,
        &[],
    );
    b.ret(vec![]);
    [load, b.finish()]
}

/// Var `var`'s encoder: `(frame) -> (bytes, len)`, its value in the unit's frame as
/// the store keeps it.
pub fn encoder_name(unit: &str, var: &str) -> String {
    format!("patina.persist.encode.{unit}.{var}")
}

/// Var `var`'s decoder: `(bytes, len, frame) -> ok`, what the store kept into the
/// unit's frame, carried as a unit's state carries it.
pub fn decoder_name(unit: &str, var: &str) -> String {
    format!("patina.persist.decode.{unit}.{var}")
}

/// The encoder and the decoder of each persisted var of `units` (laid out as
/// `layouts`), its types read in `prelude`: each the state codec of a unit of that
/// one var, at its own place in its unit's frame. A module that calls them needs
/// [`state::runtime_fns`] too.
pub fn codec_fns(
    units: &[UnitSig],
    layouts: &[FrameLayout],
    prelude: &HostPrelude,
) -> Vec<Function> {
    let mut out = Vec::new();
    for (c, layout) in units.iter().zip(layouts) {
        for (i, v) in c.vars.iter().enumerate().filter(|(_, v)| v.persist) {
            let mut one = c.clone();
            one.vars = vec![v.clone()];
            let at = FrameLayout {
                slots: vec![layout.var(i)],
                vars: 1,
                size: layout.size,
                dirty: None,
                tool: layout.tool,
            };
            out.push(state::encoder(
                &encoder_name(&c.name, &v.name),
                &one,
                &at,
                prelude,
                None,
            ));
            out.push(state::decoder(
                &decoder_name(&c.name, &v.name),
                &one,
                &at,
                prelude,
            ));
        }
    }
    out
}

/// The key `key` as data of the module: its place and length.
fn key_data(m: &mut Module, key: &str) -> (Operand, Operand) {
    let n = key.len() as i32;
    (Operand::Data(m.data(key.as_bytes().to_vec())), i32c(n))
}

/// What the store keeps under `key`: whether it keeps anything, then the bytes and
/// their length.
pub(super) fn load(b: &mut FnBuilder, m: &mut Module, key: &str) -> [Local; 3] {
    let (k, n) = key_data(m, key);
    let r = b.call_fn(LOAD, vec![k, n], &[ValTy::I32; 3]);
    [r[0], r[1], r[2]]
}

/// In a frame's making: unit `c`'s persisted vars, each read into frame `f` from
/// what the store keeps for it, under its own name or an old one ([`guest::keys`])
/// (else it keeps its starting value).
pub(super) fn load_vars(b: &mut FnBuilder, m: &mut Module, f: Local, c: &UnitSig) {
    for v in c.vars.iter().filter(|v| v.persist) {
        let keys = guest::keys(c, v);
        let [some, p, n] = load(b, m, &keys[0]);
        for was in &keys[1..] {
            let none = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(some));
            b.if_(l(none), |b| {
                let old = load(b, m, was);
                for (to, from) in [some, p, n].into_iter().zip(old) {
                    b.assign(to, patina_ir::Expr::Op(l(from)));
                }
            });
        }
        b.if_(l(some), |b| {
            b.call_fn(
                &decoder_name(&c.name, &v.name),
                vec![l(p), l(n), l(f)],
                &[ValTy::I32],
            );
        });
    }
}

/// After a run: every unit's persisted vars, given to the store from their frames
/// (`table` holds each unit's frame).
pub(super) fn save_vars(b: &mut FnBuilder, m: &mut Module, table: Local, units: &[UnitSig]) {
    for (ci, c) in units.iter().enumerate() {
        if !c.vars.iter().any(|v| v.persist) {
            continue;
        }
        let f = b.load(MemTy::I32, l(table), (ci * 4) as u32);
        for v in c.vars.iter().filter(|v| v.persist) {
            let r = b.call_fn(
                &encoder_name(&c.name, &v.name),
                vec![l(f)],
                &[ValTy::I32; 2],
            );
            let (k, n) = key_data(m, &guest::key(c, &v.name));
            b.call_fn(SAVE, vec![k, n, l(r[0]), l(r[1])], &[]);
        }
    }
}

/// The whole number kept under the store's key (the version a unit's vars were kept
/// at), read from the bytes `n` long at `p`: whether it is one, then the number.
pub(super) fn read_whole(b: &mut FnBuilder, key: &str, p: Local, n: Local) -> (Local, Local) {
    let there = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
    let v = b.set(ValTy::I64, patina_ir::Expr::Op(i64c(0)));
    let r = state::find_record(b, p, n, carry::key(record_name(key)));
    let typed = b.bin32(BinOp::GeU, l(r[1]), i32c(9));
    let found = b.bin32(BinOp::Ne, l(r[0]), i32c(0));
    let found = b.bin32(BinOp::And, l(found), l(typed));
    b.if_(l(found), |b| {
        let ty = b.load(MemTy::I64, l(r[0]), 0);
        let int = b.bin64(BinOp::Eq, l(ty), i64c(int_type() as i64));
        b.if_(l(int), |b| {
            let q = b.bin32(BinOp::Add, l(r[0]), i32c(8));
            let q = b.set(ValTy::I32, patina_ir::Expr::Op(l(q)));
            let read = state::read_plain(b, Ty::Int, q);
            b.assign(there, patina_ir::Expr::Op(i32c(1)));
            b.assign(v, patina_ir::Expr::Op(l(read[0])));
        });
    });
    (there, v)
}

/// The whole number `v` given to the store under `key`, as constant bytes.
pub(super) fn save_whole(b: &mut FnBuilder, m: &mut Module, key: &str, v: i64) {
    let bytes = whole_number(key, v);
    let len = i32c(bytes.len() as i32);
    let at = Operand::Data(m.data(bytes));
    let (k, n) = key_data(m, key);
    b.call_fn(SAVE, vec![k, n, at, len], &[]);
}

/// The name of the record the bytes under the store's key `key` hold: the var's
/// (`best`, of `Counter.best`), or the version's ([`state::VERSION_RECORD`], of
/// `Counter--version`).
fn record_name(key: &str) -> &str {
    match key.find(state::VERSION_RECORD) {
        Some(at) => &key[at..],
        None => key.split_once('.').map_or(key, |(_, var)| var),
    }
}

/// The key of a whole number's saved type ([`carry::saved_type`]).
fn int_type() -> u64 {
    carry::key(&Ty::Int.to_string())
}

/// The whole number `v` as the bytes the store's load gives for its key `key`
/// (`Counter.count`, `Counter--version`): what a var of type `int` saves, and what
/// a host whose store kept whole numbers before gives a var for one.
pub fn whole_number(key: &str, v: i64) -> Vec<u8> {
    let mut value = Vec::new();
    put_varint(&mut value, ((v << 1) ^ (v >> 63)) as u64);
    record(record_name(key), int_type(), &value)
}

/// The whole number `bytes` hold, when they hold one record of an `int`: what
/// [`whole_number`] gives, and what a var of type `int` saves.
pub fn whole_number_of(bytes: &[u8]) -> Option<i64> {
    let (ty, value) = value_of(bytes)?;
    if ty != int_type() {
        return None;
    }
    let (u, used) = get_varint(value)?;
    (used == value.len()).then_some(((u >> 1) as i64) ^ -((u & 1) as i64))
}

/// A persisted value in words, read from the bytes the store keeps: a number
/// (`1.5`, a quantity in the unit it is kept in: `1.75 m`), a bool, a string in quotes,
/// an optional of one (`none`), or, for a value of any other type, how many bytes it
/// is.
pub fn describe(bytes: &[u8]) -> String {
    let unknown = || format!("<{} bytes>", bytes.len());
    let Some((ty, value)) = value_of(bytes) else {
        return unknown();
    };
    let plain = [
        Ty::Int,
        Ty::Float,
        Ty::Angle,
        Ty::Time,
        Ty::Distance,
        Ty::Speed,
        Ty::Acceleration,
        Ty::Spin,
        Ty::Rate,
        Ty::Bool,
        Ty::Str,
    ];
    // A `T?` of a plain `T`: a byte that says it holds one, then the `T`.
    if let Some(t) = plain
        .into_iter()
        .find(|t| carry::key(&format!("{t}?")) == ty)
    {
        return match value.split_first() {
            Some((0, [])) => "none".into(),
            Some((1, rest)) => describe_plain(t, rest).unwrap_or_else(unknown),
            _ => unknown(),
        };
    }
    match plain.into_iter().find(|t| carry::key(&t.to_string()) == ty) {
        Some(t) => describe_plain(t, value).unwrap_or_else(unknown),
        None => unknown(),
    }
}

/// A value of the plain type `t`, as a record keeps it, in words.
fn describe_plain(t: Ty, value: &[u8]) -> Option<String> {
    match t {
        Ty::Int => {
            let (u, used) = get_varint(value)?;
            (used == value.len()).then(|| (((u >> 1) as i64) ^ -((u & 1) as i64)).to_string())
        }
        Ty::Bool => match value {
            [0] => Some("false".into()),
            [1] => Some("true".into()),
            _ => None,
        },
        Ty::Str => {
            let (n, used) = get_varint(value)?;
            let text = std::str::from_utf8(value.get(used..)?).ok()?;
            (text.len() as u64 == n).then(|| format!("{text:?}"))
        }
        // A quantity in the unit it is kept in, as text shows it (`1.75 m`), its
        // number to the last bit.
        t => {
            let v = f64::from_le_bytes(value.try_into().ok()?);
            let unit = match t {
                Ty::Time => " s",
                Ty::Angle => " rad",
                Ty::Spin => " rad/s",
                t => patina_sema::check::unit_words(t).unwrap_or(""),
            };
            Some(format!("{v:?}{unit}"))
        }
    }
}

/// A unit's state of one record: the format's name, then the record of `name`,
/// whose saved type's key is `ty` and whose value is `value`.
fn record(name: &str, ty: u64, value: &[u8]) -> Vec<u8> {
    let mut out = state::MAGIC.to_le_bytes().to_vec();
    out.extend(carry::key(name).to_le_bytes());
    out.extend(((value.len() + 8) as u32).to_le_bytes());
    out.extend(ty.to_le_bytes());
    out.extend(value);
    out
}

/// The saved type's key ([`carry::saved_type`], [`carry::key`]) and the value of
/// the one record the bytes the store keeps for a var hold, when they hold one.
pub fn value_of(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let word = |at: usize| -> Option<u64> {
        Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
    };
    if word(0)? != state::MAGIC {
        return None;
    }
    let len = u32::from_le_bytes(bytes.get(16..20)?.try_into().ok()?) as usize;
    let body = bytes.get(20..)?;
    if body.len() != len || len < 8 {
        return None;
    }
    Some((word(20)?, &body[8..]))
}

/// `v` as an unsigned varint, after `out`.
fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// The unsigned varint `bytes` start with, and how many bytes it takes.
fn get_varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, byte) in bytes.iter().enumerate().take(10) {
        v |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

#[cfg(test)]
#[path = "../../tests/src/generic/persist_test.rs"]
mod tests;
