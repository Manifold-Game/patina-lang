//! The net host's bundle loads: the generic backend reads its WIT, `host.json` and
//! prelude, and says what it lacks.

use patina_net::NetHost;
use patina_sema::limits::Lack;

#[test]
fn the_net_host_loads_and_lacks_what_the_toy_has() {
    let backend = NetHost.backend();
    assert!(backend.keeps_instances());
    let lacks = &backend.limits().lacks;
    for lack in [
        Lack::Random,
        Lack::Printing,
        Lack::Conserved,
        Lack::KeptUnique,
        // No `guest.mods.call-struct`: a struct's value doesn't cross to another
        // mod, so a struct leaving a dependency's trait's default is refused (P0984).
        Lack::StructDefaults,
    ] {
        assert!(lacks.contains(&lack), "the net host lacks {lack:?}");
    }
    for carried in [Lack::OtherCarriers, Lack::ModCalls, Lack::Pausing] {
        assert!(
            !lacks.contains(&carried),
            "the net host carries {carried:?}"
        );
    }
}

/// A struct that leaves a dependency's trait's function to its default is refused
/// where it is declared: the default runs in the trait's mod, and the net host carries
/// no struct's value there (no `guest.mods.call-struct`). The toy, which does, runs it
/// (`conformance/mods/struct_values.pta`).
#[test]
fn a_struct_leaving_a_dependencys_default_is_refused_without_call_struct() {
    let src = "// run: node 1 shop::Counter, beats 1
// mod shapes
pub value trait Shape {
    fn area() -> int
    fn twice() -> int => area() * 2
}
// mod shop uses shapes
pub struct Tile: Shape {
    side: int

    fn area() -> int => side * side
}

part Counter {
    var n = 0
}
";
    let render = |text: &str, d: &[patina_sema::Diagnostic]| {
        let errors: Vec<_> = d.iter().filter(|d| d.is_error()).cloned().collect();
        patina_interp::front::render(text, &errors)
    };
    let Err(why) = patina_net::run::build::Program::of(src, &render) else {
        panic!("the struct is refused");
    };
    assert!(
        why.contains("P0984") && why.contains("carries no struct's value to another mod"),
        "{why}"
    );
}
