//! Generated programs on the net host's many nodes run the same on its three runners
//! (`docs/fuzzing.md`): the interpreter with a world for each node, the core module on
//! wasmi, and the component on wasmtime. Parts call other nodes' parts, which may fail
//! and undo, and start calls that wait, then call a part on another node that waits
//! too, or wait for another node's event; the mod is reloaded between beats.

use std::time::Duration;

use patina_fuzz::campaign::programs;
use patina_fuzz::net::{self, Program};
use patina_fuzz::rng::Rng;

fn check(p: &Program) -> Result<(), String> {
    net::transcripts(&p.source()).map(|_| ())
}

#[test]
fn programs_on_many_nodes_agree_on_every_runner() {
    programs(
        "net",
        120,
        Duration::from_secs(60),
        net::program,
        check,
        Program::smaller,
        Program::source,
    );
}

/// The generator's programs build and run: a check of the generator, not the compiler.
#[test]
fn the_generator_writes_programs_that_run() {
    for i in 0..20 {
        let p = net::program(&mut Rng::case(0x6e37, i));
        if let Err(e) = net::transcripts(&p.source()) {
            assert!(e.starts_with("runners:"), "case {i}: {e}\n{}", p.source());
        }
    }
}
