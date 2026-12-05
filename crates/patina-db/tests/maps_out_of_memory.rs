//! A run that runs out of memory over its maps says so in words, as other run faults
//! do, and a mod with no map pays nothing for that [decisions, Maps: "A run that runs
//! out of memory over its maps says so in words"; D61]. The allocator's trap calls
//! the host's `failing` first, with words that name the maps in a mod that has one;
//! `cabi_realloc`'s own allocator only traps, since the host calls it inside a call of
//! its own. Each mod is built from a string against Manifold's real host bundle and
//! run on a scripted host, whose memory stops growing at 256 MiB; fails without an
//! engine.

mod review_backend_support;

use patina_interp::Trap;
use patina_interp::scripted::Scripted;
use patina_ir::runtime::{ALLOC, ALLOC_BARE};
use review_backend_support::*;

/// A map, and a run that doubles a text into it until a run's memory can't hold it.
const HOARD: &str = "component Hoard {
    var kept: [int: string] = [:]

    on use(other) {
        var text = \"0123456789abcdef\"
        var i = 0
        while i < 40 {
            text = \"{text}{text}\"
            kept[i] = text
            i += 1
        }
    }
}
";

/// The same run with no map: the text only grows, and the turns are counted.
const PLAIN: &str = "component Hoard {
    var length = 0

    on use(other) {
        var text = \"0123456789abcdef\"
        var i = 0
        while i < 40 {
            text = \"{text}{text}\"
            i += 1
            length = i
        }
    }
}
";

fn run_out(src: &str) -> (Result<(), Trap>, Vec<String>) {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("hoard.pta", src)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.server = true;
    // The entity has the component, its vars as they start.
    h.parts
        .insert((4, part("hoard")), default_of(&decls, "hoard"));
    let mut run = Run::new(&linked, h);
    let got = run.dispatch("Hoard", "use", (4, 40), (5, 50)).map(|_| ());
    (got, run.host().failing.clone())
}

/// The run fails at the line it was on, and the reason it gives names its maps.
#[test]
fn a_run_out_of_memory_over_its_maps_says_so_in_words() {
    if backend().is_none() {
        return;
    }
    let (got, failing) = run_out(HOARD);
    let line = HOARD
        .lines()
        .position(|l| l.contains("text = \"{text}{text}\""))
        .unwrap() as u32
        + 1;
    assert!(
        matches!(got, Err(Trap::Unreachable { line: l }) if l == line),
        "{got:?} {failing:?}"
    );
    assert_eq!(
        failing.last().map(String::as_str),
        Some(patina_manifold::OUT_OF_MEMORY)
    );
    assert!(patina_manifold::OUT_OF_MEMORY.contains("its maps hold too much"));
}

/// In a mod with no map the words say only that the run needed more memory than a
/// run may have.
#[test]
fn a_run_out_of_memory_without_maps_says_so_without_them() {
    if backend().is_none() {
        return;
    }
    let (got, failing) = run_out(PLAIN);
    assert!(
        matches!(got, Err(Trap::Unreachable { .. })),
        "{got:?} {failing:?}"
    );
    assert_eq!(
        failing.last().map(String::as_str),
        Some(patina_manifold::OUT_OF_MEMORY_PLAIN)
    );
}

/// The words are in the allocator of a mod with maps, at its trap; the allocator
/// `cabi_realloc` calls has none, so the host's own call into the run never calls
/// the host back.
#[test]
fn the_maps_words_are_in_the_allocator_and_not_in_cabi_realloc() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hoard.pta", HOARD)]));
    let f = |name: &str| {
        linked
            .pir
            .functions
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    let fail = patina_manifold::glue_ext::FAIL_HERE;
    let calls = |name: &str| {
        let printed = patina_ir::print::function(f(name));
        printed.contains(fail)
    };
    assert!(calls(ALLOC), "{}", patina_ir::print::function(f(ALLOC)));
    assert!(!calls(ALLOC_BARE));
    let words = patina_manifold::OUT_OF_MEMORY.as_bytes();
    assert!(
        linked
            .pir
            .data
            .iter()
            .any(|d| d.windows(words.len()).any(|w| w == words)),
        "the maps' words are in the module"
    );
}
