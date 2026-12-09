//! Finding carriers on a generic host (`guest.find`): `world.all(Unit)` and
//! `world.count(Unit)` through the host's `all`, and `world.all(Unit, within:, of:)`
//! and `nearby` through its `near`.
//!
//! Lowering calls `patina.query.unit.<Unit>(region, within, x, y, z) -> (rows, n)`
//! for each, `region` 1 when the code names a place; this module provides it for
//! each unit the mod's code finds, over the two imports, which name the unit by its
//! identity (`bells::Bell`, [`super::UnitNames`]), however the code wrote it. The
//! host answers handles;
//! each becomes an entity's row of the list (its handle, its lasting id, which a
//! generic host's handle is, and no player). A host of singletons finds carriers
//! too: its units' one copy is on the carriers it lists, which code may count, keep
//! and hand to the host's functions.
//!
//! A host without `all` or `near` can't find that way, and the checker refuses the
//! code where it is written ([`patina_sema::limits::Lack::Finding`],
//! [`patina_sema::limits::Lack::FindingNear`], P0989); the link refuses it again
//! here for a case the checker missed (P0990).

use patina_host::description::GuestFind;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{
    BinOp, Callee, Expr, Function, Import, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};
use patina_wasm::abi::CoreSig;
use wit_parser::Resolve;

use super::UnitNames;
use crate::scan;

/// The prefix of the entries lowering calls to find a unit's carriers.
const QUERY: &str = "patina.query.unit.";

/// `patina.generic.all(unit, unit_len) -> (rows, n)`: every carrier of the unit, as
/// the host's `guest.find.all` lists them, made a list of entities.
const ALL: &str = "patina.generic.all";
/// `patina.generic.near(unit, unit_len, x, y, z, within) -> (rows, n)`: the
/// carriers of the unit near a place, nearest first, as `guest.find.near` lists them.
const NEAR: &str = "patina.generic.near";

/// `all`'s shape.
const ALL_SHAPE: &str = "func(string) -> list<u64>";
/// `near`'s shape.
const NEAR_SHAPE: &str = "func(string, f64, f64, f64, f64) -> list<u64>";

/// The host's functions that find carriers (`guest.find`), as the module imports
/// them, checked when the host loads.
#[derive(Clone, Debug, Default)]
pub struct FindCalls {
    /// `all: func(unit: string) -> list<u64>`.
    pub all: Option<CoreSig>,
    /// `near: func(unit: string, x: f64, y: f64, z: f64, within: f64) -> list<u64>`.
    pub near: Option<CoreSig>,
}

/// `guest.find`, checked: each member's function in the WIT, of its shape.
pub(super) fn find_calls(
    resolve: &Resolve,
    find: &GuestFind,
    version: &str,
) -> Result<FindCalls, String> {
    let import = |member: &str, named: &Option<String>, shape: &str| {
        named
            .as_deref()
            .map(|n| super::members::import(resolve, &format!("find.{member}"), n, shape, version))
            .transpose()
    };
    Ok(FindCalls {
        all: import("all", &find.all, ALL_SHAPE)?,
        near: import("near", &find.near, NEAR_SHAPE)?,
    })
}

/// The units whose carriers `m`'s code finds, by name.
pub(super) fn found(m: &Module) -> Vec<String> {
    scan::called_with_prefix(m, QUERY)
}

/// What `m`'s code finds (`units`, [`found`]), made: each unit's entry and the
/// glue under them, and the imports, each unit named to the host by its identity
/// in `names`. Refused when the code finds a way the host doesn't: every carrier
/// without `all`, by distance without `near`.
pub(super) fn functions(
    m: &mut Module,
    units: &[String],
    calls: &FindCalls,
    names: &UnitNames,
) -> Result<(Vec<Function>, Vec<Import>), String> {
    if units.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let (plain, near) = ways(m);
    if plain && calls.all.is_none() {
        return Err(format!(
            "the mod's code finds every carrier of `{}` (`world.all`), and this host \
             names no `guest.find.all` that lists them",
            units[0]
        ));
    }
    if near && calls.near.is_none() {
        return Err(
            "`world.all(…, within:, of:)` finds by distance, and this host names no \
             `guest.find.near` that knows a carrier's place: find them all and measure each"
                .into(),
        );
    }
    let mut out = Vec::new();
    let mut imports = Vec::new();
    if let Some(all) = calls.all.as_ref().filter(|_| plain) {
        out.push(list_glue(ALL, all, 2));
        imports.push(all.import());
    }
    if let Some(n) = calls.near.as_ref().filter(|_| near) {
        out.push(list_glue(NEAR, n, 6));
        imports.push(n.import());
    }
    for unit in units {
        let identity = names.of_held(unit)?;
        out.push(query_fn(m, (unit, identity), plain, near));
    }
    Ok((out, imports))
}

/// Whether `m`'s code finds every carrier of a unit (no place), and whether it
/// finds by distance: lowering passes `region` as a constant, 1 with a place.
fn ways(m: &Module) -> (bool, bool) {
    let (mut plain, mut near) = (false, false);
    for f in &m.functions {
        scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                args,
                ..
            } = i
                && name.starts_with(QUERY)
            {
                match args.first() {
                    Some(Operand::I32(0)) => plain = true,
                    _ => near = true,
                }
            }
        });
    }
    (plain, near)
}

/// `name(params…) -> (rows, n)` over `sig`, a host function that answers a
/// `list<u64>` of handles through a return area after its `params` flat
/// parameters: the handles made a list of entities (each row its handle, its lasting
/// id, which a generic host's handle is, and no player).
fn list_glue(name: &str, sig: &CoreSig, params: usize) -> Function {
    let ps = sig.params[..params].to_vec();
    let mut b = FnBuilder::new(name, ps, vec![ValTy::I32; 2]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    let mut args: Vec<Operand> = (0..params).map(|i| l(b.param(i))).collect();
    args.push(l(area));
    b.call(
        Callee::Import {
            module: sig.module.clone(),
            name: sig.name.clone(),
        },
        args,
        &[],
    );
    let handles = b.load(MemTy::I32, l(area), 0);
    let n = b.load(MemTy::I32, l(area), 4);
    let row = patina_ir::ENTITY_BYTES as i32;
    let size = b.bin32(BinOp::Mul, l(n), i32c(row));
    let size = b.bin32(BinOp::Add, l(size), i32c(8));
    let rows = b.call_fn(runtime::ALLOC, vec![l(size), i32c(8)], &[ValTy::I32])[0];
    each(&mut b, n, |b, i| {
        let from = b.bin32(BinOp::Mul, l(i), i32c(8));
        let from = b.bin32(BinOp::Add, l(handles), l(from));
        let h = b.load(MemTy::I64, l(from), 0);
        let to = b.bin32(BinOp::Mul, l(i), i32c(row));
        let to = b.bin32(BinOp::Add, l(rows), l(to));
        b.store(MemTy::I64, l(to), 0, l(h));
        b.store(MemTy::I64, l(to), 8, l(h));
        b.store(MemTy::I64, l(to), 16, i64c(0));
    });
    b.ret(vec![l(rows), l(n)]);
    b.finish()
}

/// `patina.query.unit.<Unit>(region, within, x, y, z) -> (rows, n)`: the unit's
/// carriers near the place when `region` is 1 ([`NEAR`]), else every one ([`ALL`]).
/// The unit is named as the mod holds it (`chimes.Bell`) and as the host knows it,
/// by its identity (`chimes::Bell`). `plain` and `near` say which of the two the
/// module calls at all.
fn query_fn(m: &mut Module, (unit, identity): (&str, &str), plain: bool, near: bool) -> Function {
    let params = vec![ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64, ValTy::F64];
    let mut b = FnBuilder::new(format!("{QUERY}{unit}"), params, vec![ValTy::I32; 2]);
    let (name, len) = super::identity::data(m, identity);
    let (rows, n) = (b.local(ValTy::I32), b.local(ValTy::I32));
    let found = |b: &mut FnBuilder, r: Vec<Local>| {
        b.assign(rows, Expr::Op(l(r[0])));
        b.assign(n, Expr::Op(l(r[1])));
    };
    if near {
        let region = b.param(0);
        b.if_(l(region), |b| {
            let args = vec![
                name.clone(),
                len.clone(),
                l(b.param(2)),
                l(b.param(3)),
                l(b.param(4)),
                l(b.param(1)),
            ];
            let r = b.call_fn(NEAR, args, &[ValTy::I32; 2]);
            found(b, r);
        });
    }
    if plain {
        let region = b.param(0);
        let none = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(region));
        b.if_(l(none), |b| {
            let r = b.call_fn(ALL, vec![name.clone(), len.clone()], &[ValTy::I32; 2]);
            found(b, r);
        });
    }
    b.ret(vec![l(rows), l(n)]);
    b.finish()
}

/// `body(i)` for each `i` from 0 below `n`.
fn each(b: &mut FnBuilder, n: Local, body: impl FnOnce(&mut FnBuilder, Local)) {
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        body(b, i);
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
}
