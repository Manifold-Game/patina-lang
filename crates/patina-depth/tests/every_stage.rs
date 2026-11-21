//! Every stage of the compiler fits its share of the stack on the deepest code the
//! language allows (`specs/compiler-depth.md`): the parser, the checker, lowering, the
//! backend's link and the drops each use at most [`STAGE_STACK`] (a quarter of the
//! [`patina_depth::COMPILER_STACK`] every host gives the compiler) on each of
//! [`SHAPES`], as deep as the parser takes it, in whatever profile the tests are built
//! with (a debug build by default, the dearest).
//!
//! Each stage's stack is measured ([`patina_depth::stack_used`]), not run on a small
//! stack: a stage that grows past its share is a number in this test's failure, with
//! every other stage's beside it, not a process that ended. The table is printed
//! (`--nocapture`). Fails without an engine, as the backend's tests do
//! (`PATINA_SKIP_ENGINE_TESTS=1` measures the rest).
//!
//! The same is measured on wasm32 by `depth-probe` (`probe-wasm.sh`).

#[path = "../stages.rs"]
mod stages;

use patina_depth::{SHAPES, STAGE_STACK};
use stages::{STAGES, backend, measure};

#[test]
fn every_stage_fits_its_share_of_the_stack_at_the_limit() {
    let backend = backend();
    if backend.is_none() && std::env::var_os("PATINA_SKIP_ENGINE_TESTS").is_none_or(|v| v != "1") {
        panic!(
            "no engine: set PATINA_MANIFOLD_ENGINE to a Manifold checkout (or link one at engine/); \
             PATINA_SKIP_ENGINE_TESTS=1 measures every stage but the link"
        );
    }
    let mut over = Vec::new();
    eprintln!("| Shape | Levels | Parse | Check | Lower | Link | Drop |");
    eprintln!("|---|---:|---:|---:|---:|---:|---:|");
    for shape in SHAPES {
        let (k, stages) = measure(*shape, backend.clone());
        let kib = |b: &Option<usize>| b.map_or("-".to_string(), |b| b.div_ceil(1024).to_string());
        eprintln!(
            "| {} | {k} | {} | {} | {} | {} | {} |",
            shape.name,
            kib(&stages[0]),
            kib(&stages[1]),
            kib(&stages[2]),
            kib(&stages[3]),
            kib(&stages[4]),
        );
        for (stage, used) in STAGES.iter().zip(stages) {
            if let Some(used) = used.filter(|u| *u > STAGE_STACK) {
                over.push(format!(
                    "{}, {k} deep: {stage} used {} KiB, over the {} KiB a stage may use",
                    shape.name,
                    used.div_ceil(1024),
                    STAGE_STACK / 1024
                ));
            }
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}
