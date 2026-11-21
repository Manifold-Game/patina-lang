//! `depth-probe [shape…]`: the stack each stage of the compiler spends on every deep
//! shape ([`patina_depth::SHAPES`]) at the deepest the language allows, in KiB, and per
//! level; exits 1 when a stage needs more than [`patina_syntax::STAGE_STACK`].
//! Natively (`cargo run --example depth-probe`, either profile) and on wasm32-wasip1
//! (`probe-wasm.sh`, under node, the engine mapped at `/engine`). With no engine
//! (`PATINA_MANIFOLD_ENGINE`, else `engine/` beside the workspace) the link is not
//! measured.

#[path = "../stages.rs"]
mod stages;

use patina_depth::SHAPES;
use patina_syntax::STAGE_STACK;
use stages::{STAGES, backend, measure};

fn main() {
    let only: Vec<String> = std::env::args().skip(1).collect();
    let backend = backend();
    let target = if cfg!(target_family = "wasm") {
        "wasm32"
    } else {
        "native"
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("## {target}, {profile}: stack a stage uses at the deepest the parser takes, KiB");
    println!();
    println!("| Shape | Levels | Parse | Check | Lower | Link | Drop | Most a level |");
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    let mut worst = (0usize, "", "");
    for shape in SHAPES {
        if !only.is_empty() && !only.iter().any(|o| shape.name.contains(o.as_str())) {
            continue;
        }
        let (k, stages) = measure(*shape, backend.clone());
        let kib = |b: Option<usize>| b.map_or("-".to_string(), |b| (b.div_ceil(1024)).to_string());
        let most = stages.iter().flatten().copied().max().unwrap_or(0);
        for (stage, b) in STAGES.iter().zip(&stages) {
            if b.is_some_and(|b| b > worst.0) {
                worst = (b.unwrap(), shape.name, stage);
            }
        }
        println!(
            "| {} | {k} | {} | {} | {} | {} | {} | {:.2} |",
            shape.name,
            kib(stages[0]),
            kib(stages[1]),
            kib(stages[2]),
            kib(stages[3]),
            kib(stages[4]),
            most as f64 / 1024.0 / k as f64,
        );
    }
    println!();
    println!(
        "most: {} KiB ({}, {}); a stage may use {} KiB (`STAGE_STACK`)",
        worst.0.div_ceil(1024),
        worst.1,
        worst.2,
        STAGE_STACK / 1024
    );
    if worst.0 > STAGE_STACK {
        std::process::exit(1);
    }
}
