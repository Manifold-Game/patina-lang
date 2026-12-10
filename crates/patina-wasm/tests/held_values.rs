//! A value read once, by the instruction right after the one that works it out,
//! stays on the stack: the wasm backend sets no local for it. These pin what it
//! emits, instruction by instruction, since nothing in the compiler's own tests
//! runs wasm: a held value that is never emitted is a local read before it is set,
//! which validates and is wrong.

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Module, ValTy};

/// How these tests assemble: no host reads the debug section here.
const TEST_ASSEMBLY: patina_wasm::AssembleOptions<'static> = patina_wasm::AssembleOptions {
    producer: "test",
    debug_section: "test.debug",
};

/// The operators of the module's function `name`, as text, without its `end`.
fn emitted(f: Function) -> Vec<String> {
    use wasmparser::{Parser, Payload};
    let mut m = Module::new();
    m.functions.push(f);
    let core = patina_wasm::assemble(&m, &TEST_ASSEMBLY).expect("it assembles");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&core.bytes)
        .expect("a valid module");
    let mut out = Vec::new();
    for p in Parser::new(0).parse_all(&core.bytes) {
        if let Payload::CodeSectionEntry(body) = p.unwrap() {
            for op in body.get_operators_reader().unwrap() {
                out.push(format!("{:?}", op.unwrap()));
            }
        }
    }
    out.pop();
    out
}

fn gets(ops: &[String], local: u32) -> usize {
    let get = format!("LocalGet {{ local_index: {local} }}");
    ops.iter().filter(|o| **o == get).count()
}

fn sets(ops: &[String]) -> usize {
    ops.iter().filter(|o| o.starts_with("LocalSet")).count()
}

/// `t = a + 1; u = t * 2; return u`: both values are worked out where they are
/// wanted, the first inside the second.
#[test]
fn a_chain_of_values_is_one_expression() {
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let t = b.bin32(BinOp::Add, l(b.param(0)), i32c(1));
    let u = b.bin32(BinOp::Mul, l(t), i32c(2));
    b.ret(vec![l(u)]);
    let ops = emitted(b.finish());
    assert_eq!(
        ops,
        [
            "LocalGet { local_index: 0 }",
            "I32Const { value: 1 }",
            "I32Add",
            "I32Const { value: 2 }",
            "I32Mul",
            "Return",
            // What ends a function that gives a value back.
            "Unreachable",
        ]
    );
}

/// A value read twice, or read later than the next instruction, keeps its local.
#[test]
fn a_value_read_twice_or_later_keeps_its_local() {
    // Twice.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let t = b.bin32(BinOp::Add, l(b.param(0)), i32c(1));
    let u = b.bin32(BinOp::Mul, l(t), l(t));
    b.ret(vec![l(u)]);
    let ops = emitted(b.finish());
    assert_eq!((sets(&ops), gets(&ops, 1)), (1, 2), "{ops:?}");

    // Later: another instruction stands between.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let t = b.bin32(BinOp::Add, l(b.param(0)), i32c(1));
    b.store(MemTy::I32, i32c(64), 0, i32c(7));
    b.ret(vec![l(t)]);
    let ops = emitted(b.finish());
    assert_eq!((sets(&ops), gets(&ops, 1)), (1, 1), "{ops:?}");

    // Set twice.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let t = b.set(ValTy::I32, Expr::Op(i32c(1)));
    b.assign(t, Expr::Op(i32c(2)));
    b.ret(vec![l(t)]);
    let ops = emitted(b.finish());
    assert_eq!(sets(&ops), 2, "{ops:?}");
}

/// A value held for an `if`'s condition, for a store's address and value, and for
/// a call's argument: each is emitted at the place its local was read.
#[test]
fn a_held_value_is_emitted_where_it_is_read() {
    // A store: the address is pushed first, then the held value.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![]);
    let v = b.bin32(BinOp::Add, l(b.param(0)), i32c(5));
    b.store(MemTy::I32, i32c(64), 0, l(v));
    b.ret(vec![]);
    let ops = emitted(b.finish());
    assert_eq!(sets(&ops), 0, "{ops:?}");
    assert_eq!(
        &ops[..4],
        [
            "I32Const { value: 64 }",
            "LocalGet { local_index: 0 }",
            "I32Const { value: 5 }",
            "I32Add",
        ]
    );

    // An `if`: the condition, then the branch.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let zero = b.bin32(BinOp::Eq, l(b.param(0)), i32c(0));
    b.if_(l(zero), |b| b.ret(vec![i32c(1)]));
    b.ret(vec![i32c(2)]);
    let ops = emitted(b.finish());
    assert_eq!(sets(&ops), 0, "{ops:?}");
    assert_eq!(
        &ops[..4],
        [
            "LocalGet { local_index: 0 }",
            "I32Const { value: 0 }",
            "I32Eq",
            "If { blockty: Empty }",
        ]
    );

    // A value worked out before an `if` and read inside it is not the `if`'s own
    // operand: it keeps its local.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let t = b.bin32(BinOp::Add, l(b.param(0)), i32c(1));
    b.if_(l(b.param(0)), |b| b.ret(vec![l(t)]));
    b.ret(vec![i32c(2)]);
    let ops = emitted(b.finish());
    assert_eq!((sets(&ops), gets(&ops, 1)), (1, 1), "{ops:?}");

    // A value set in a loop and read by the next instruction, every time round.
    let mut b = FnBuilder::new("f", vec![ValTy::I32], vec![ValTy::I32]);
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(b.param(0)));
        b.emit(Inst::BrIf(l(done), 1));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(i)]);
    let ops = emitted(b.finish());
    // `i` is set twice (before the loop and in it); `done` is held for the `br_if`.
    assert_eq!(sets(&ops), 2, "{ops:?}");
    assert!(ops.contains(&"I32GeS".to_string()));
}
