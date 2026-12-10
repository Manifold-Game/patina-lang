//! `assemble` and names (review finding BK1): functions are found by name, so two of
//! one name are a broken module, never "the second one wins".

use patina_ir::build::{FnBuilder, i32c};
use patina_ir::{Export, Module, ValTy};

/// How these tests assemble: no host reads the debug section here.
const TEST_ASSEMBLY: patina_wasm::AssembleOptions<'static> = patina_wasm::AssembleOptions {
    producer: "test",
    debug_section: "test.debug",
};

fn answer(name: &str, n: i32) -> patina_ir::Function {
    let mut b = FnBuilder::new(name, vec![], vec![ValTy::I32]);
    b.ret(vec![i32c(n)]);
    b.finish()
}

#[test]
fn bk1_two_functions_of_one_name_do_not_assemble() {
    let mut m = Module::new();
    m.functions.push(answer("X.use", 1));
    m.functions.push(answer("X.use", 100));
    let Err(err) = patina_wasm::assemble(&m, &TEST_ASSEMBLY) else {
        panic!("two functions of one name are an error");
    };
    assert!(err.contains("`X.use`") && err.contains("twice"), "{err}");
}

#[test]
fn bk1_two_exports_of_one_name_do_not_assemble() {
    let mut m = Module::new();
    m.functions.push(answer("a", 1));
    m.functions.push(answer("b", 2));
    for func in ["a", "b"] {
        m.exports.push(Export {
            name: "run".into(),
            func: func.into(),
        });
    }
    let Err(err) = patina_wasm::assemble(&m, &TEST_ASSEMBLY) else {
        panic!("two exports of one name are an error");
    };
    assert!(err.contains("`run`") && err.contains("twice"), "{err}");
}

#[test]
fn distinct_names_assemble() {
    let mut m = Module::new();
    m.functions.push(answer("a", 1));
    m.functions.push(answer("b", 2));
    assert!(patina_wasm::assemble(&m, &TEST_ASSEMBLY).is_ok());
}
