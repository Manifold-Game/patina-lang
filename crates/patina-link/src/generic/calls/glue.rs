//! The low-level functions the call ABI's code calls ([`super::CALL`],
//! [`super::CALL_STRUCT`], [`super::THINGS`], [`patina_ir::MOD_LOADED`]), over the
//! host's `guest.mods`
//! imports, the canonical ABI's way.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Callee, Function, Import, MemTy, Module, ValTy, runtime};
use patina_wasm::abi::CoreSig;

use super::{CALL, CALL_STRUCT, ModCalls, THINGS, THINGS_NEAR};
use crate::scan;

/// The low-level functions `m`'s code calls, over `calls`' imports, and the imports.
/// A call the host's `guest.mods` doesn't name is left out, for the link's check of
/// what is provided to name.
pub(in crate::generic) fn glue_fns(m: &Module, calls: &ModCalls) -> (Vec<Function>, Vec<Import>) {
    let mut out = Vec::new();
    let mut imports = Vec::new();
    if let Some((call, _)) = &calls.call
        && scan::module_calls(m, CALL)
    {
        out.push(call_glue(call));
        imports.push(call.import());
    }
    if let Some(call_struct) = &calls.call_struct
        && scan::module_calls(m, CALL_STRUCT)
    {
        out.push(call_struct_glue(call_struct));
        imports.push(call_struct.import());
    }
    if let Some(things) = &calls.things
        && scan::module_calls(m, THINGS)
    {
        out.push(things_glue(things));
        imports.push(things.import());
    }
    if let Some(near) = &calls.near
        && scan::module_calls(m, THINGS_NEAR)
    {
        out.push(things_near_glue(near));
        imports.push(near.import());
    }
    if let Some(loaded) = &calls.loaded
        && scan::module_calls(m, patina_ir::MOD_LOADED)
    {
        out.push(loaded_glue(loaded));
        imports.push(loaded.import());
    }
    if let Some((raise, _)) = &calls.raise
        && scan::module_calls(m, super::super::events::RAISE)
    {
        out.push(raise_glue(raise));
        imports.push(raise.import());
    }
    (out, imports)
}

/// [`super::super::events::RAISE`]: `raise(event, handle, payload: list<u8>)`, its
/// values passed as they are.
fn raise_glue(sig: &CoreSig) -> Function {
    let params = vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32];
    let mut b = FnBuilder::new(super::super::events::RAISE, params, vec![]);
    let args = (0..4).map(|i| l(b.param(i))).collect();
    b.call(import(sig), args, &[]);
    b.ret(vec![]);
    b.finish()
}

fn import(sig: &CoreSig) -> Callee {
    Callee::Import {
        module: sig.module.clone(),
        name: sig.name.clone(),
    }
}

/// [`CALL`]: `call(unit, function, handle, args) -> result<list<u8>, list<u8>>`,
/// its return area the case (0 for `ok`) and the list.
fn call_glue(sig: &CoreSig) -> Function {
    let params = vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32];
    let mut b = FnBuilder::new(CALL, params, vec![ValTy::I32; 3]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(12), i32c(4)], &[ValTy::I32])[0];
    let mut args: Vec<_> = (0..5).map(|i| l(b.param(i))).collect();
    args.push(l(area));
    b.call(import(sig), args, &[]);
    let case = b.load(MemTy::U8, l(area), 0);
    let ok = b.bin32(BinOp::Eq, l(case), i32c(0));
    let bytes = b.load(MemTy::I32, l(area), 4);
    let len = b.load(MemTy::I32, l(area), 8);
    b.ret(vec![l(ok), l(bytes), l(len)]);
    b.finish()
}

/// [`CALL_STRUCT`]: `call-struct(key: string, function, args) -> result<list<u8>,
/// list<u8>>`, its return area the case (0 for `ok`) and the list.
fn call_struct_glue(sig: &CoreSig) -> Function {
    let params = vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32];
    let mut b = FnBuilder::new(CALL_STRUCT, params, vec![ValTy::I32; 3]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(12), i32c(4)], &[ValTy::I32])[0];
    let mut args: Vec<_> = (0..5).map(|i| l(b.param(i))).collect();
    args.push(l(area));
    b.call(import(sig), args, &[]);
    let case = b.load(MemTy::U8, l(area), 0);
    let ok = b.bin32(BinOp::Eq, l(case), i32c(0));
    let bytes = b.load(MemTy::I32, l(area), 4);
    let len = b.load(MemTy::I32, l(area), 8);
    b.ret(vec![l(ok), l(bytes), l(len)]);
    b.finish()
}

/// [`THINGS`]: `things(find, on: option<u64>) -> list<tuple<u64, u64>>`, its
/// return area the list.
fn things_glue(sig: &CoreSig) -> Function {
    let mut b = FnBuilder::new(
        THINGS,
        vec![ValTy::I64, ValTy::I32, ValTy::I64],
        vec![ValTy::I32; 2],
    );
    let area = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    let args = vec![l(b.param(0)), l(b.param(1)), l(b.param(2)), l(area)];
    b.call(import(sig), args, &[]);
    let rows = b.load(MemTy::I32, l(area), 0);
    let n = b.load(MemTy::I32, l(area), 4);
    b.ret(vec![l(rows), l(n)]);
    b.finish()
}

/// [`THINGS_NEAR`]: `near(find, x, y, z, within) -> list<tuple<u64, u64>>`, its
/// return area the list.
fn things_near_glue(sig: &CoreSig) -> Function {
    let mut params = vec![ValTy::I64];
    params.extend([ValTy::F64; 4]);
    let mut b = FnBuilder::new(THINGS_NEAR, params, vec![ValTy::I32; 2]);
    let area = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    let mut args: Vec<_> = (0..5).map(|i| l(b.param(i))).collect();
    args.push(l(area));
    b.call(import(sig), args, &[]);
    let rows = b.load(MemTy::I32, l(area), 0);
    let n = b.load(MemTy::I32, l(area), 4);
    b.ret(vec![l(rows), l(n)]);
    b.finish()
}

/// [`patina_ir::MOD_LOADED`]: `loaded(name: string) -> bool`.
fn loaded_glue(sig: &CoreSig) -> Function {
    let mut b = FnBuilder::new(
        patina_ir::MOD_LOADED,
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let r = b.call(
        import(sig),
        vec![l(b.param(0)), l(b.param(1))],
        &[ValTy::I32],
    );
    b.ret(vec![l(r[0])]);
    b.finish()
}
