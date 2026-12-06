//! A function's parameter may take one of the mod's own components (`fn take(d:
//! Door)`) (docs/decisions.md, "A member is used by its bare name"; the owner's
//! decision, 2026-12-05): a call passes the component on an entity (`by.Door`,
//! `self`, a kept `Door?`), and the body uses it as `entity.Door` is used: its `pub
//! fn`s called, its vars read, its `pub var`s changed, and handed on where a trait it
//! offers is wanted, as the thing of it. A dependency's component is no parameter's
//! type (P0201).
//!
//! Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The errors building `src`: code and line (from 1).
fn errors(src: &str) -> Option<Vec<(&'static str, usize)>> {
    let backend = backend()?;
    let b = build(&backend, &[("mod.pta", src)]);
    Some(
        b.diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| {
                let line = src[..d.range.start as usize].matches('\n').count() + 1;
                (d.code, line)
            })
            .collect(),
    )
}

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

const DOORS: &str = "component Door {
    var opens = 0
    pub var shut = true

    pub fn open() {
        opens += 1
    }
}

component Knocker {
    var got = 0
    var kept: Door? = none

    fn take(d: Door) -> int {
        d.open()
        d.shut = false
        d.shut = !d.shut
        return d.opens
    }

    on use(by: Entity with Door) {
        got = take(by.Door)
        kept = by.Door
    }
}
";

/// A parameter takes the mod's own component on an entity: its `pub fn` called, its
/// var read through the function made for it, its `pub var` changed through the ones
/// made for that.
#[test]
fn a_parameter_takes_the_mods_own_component() {
    let Some(e) = errors(DOORS) else { return };
    assert_eq!(e, vec![]);
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", DOORS)]));
    let take = patina_ir::print::function(
        linked
            .pir
            .function("Knocker.take")
            .expect("the function taking a Door"),
    );
    for want in [
        "Door.opens#get",
        "Door.shut#get",
        "Door.open",
        "Door.shut#set",
    ] {
        assert!(take.contains(want), "{want}: {take}");
    }
}

const BELL: &str = "trait Chime {
    fn ring() -> int
}

component Bell: Chime {
    var rung = 0

    fn ring() -> int => 7

    fn sound(c: Chime) -> int => c.ring()

    fn through(b: Bell) -> int => sound(b)

    on use(by: Entity) {
        rung = through(self)
    }
}
";

/// A component a parameter takes is handed on where a trait the component offers is
/// wanted, as the thing of it on its entity: the call through it reaches the
/// component's own function.
#[test]
fn a_component_parameter_is_handed_on_where_a_trait_is_wanted() {
    let Some(e) = errors(BELL) else { return };
    assert_eq!(e, vec![]);
    assert_eq!(
        used(BELL, "Bell", "bell", Bytes::default().int(0).done()),
        Bytes::default().int(7).done()
    );
}

/// A parameter may take one that may be missing (`d: Door?`): a kept one, one asked
/// for, or `none`.
#[test]
fn a_component_parameter_may_be_missing() {
    let src = "component Door {
    var opens = 0
}

fn count(d: Door?) -> int {
    if let x = d {
        return x.opens
    }
    return 0
}

component Knocker {
    var got = 0
    var kept: Door? = none

    on use(by: Entity) {
        got = count(kept) + count(by.Door?) + count(none)
    }
}
";
    let Some(e) = errors(src) else { return };
    assert_eq!(e, vec![]);
}

/// What a component parameter isn't: given an entity (P0301), a dependency's
/// component or a name no component has (P0201), or a trait the component doesn't
/// offer handed on (P0301).
#[test]
fn what_a_component_parameter_isnt() {
    let src = "trait Glow {
    fn shine() -> int
}

component Door {
    var opens = 0
}

fn glow(g: Glow) -> int => g.shine()

fn take(d: Door) -> int => glow(d)

fn knock(d: Dor) -> int => 1

component Knocker {
    var got = 0

    on use(by: Entity) {
        got = take(by)
    }
}
";
    let Some(e) = errors(src) else { return };
    assert_eq!(
        e,
        vec![("P0301", 11), ("P0201", 13), ("P0301", 19)],
        "{e:#?}"
    );
}
