//! `self` in a component's code is the whole component (docs/decisions.md, "A member
//! is used by its bare name"): it is kept as `entity.Door` is (`var kept: Door?`), and
//! handed where a trait the component offers is wanted, as the thing of it on its own
//! entity. Its members are still used by their bare names: `self.clicks`, read,
//! changed or called, is P0204.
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

const BELL: &str = "trait Chime {
    fn ring() -> int
}

component Bell: Chime {
    var rung = 0

    fn ring() -> int => 7

    fn sound(c: Chime) -> int => c.ring()

    on use(by: Entity) {
        rung = sound(self)
    }
}
";

/// `self` handed where a trait its component offers is wanted is the thing of the
/// component on its own entity: the call through it reaches the component's own
/// function.
#[test]
fn self_is_handed_where_a_trait_it_offers_is_wanted() {
    let Some(e) = errors(BELL) else { return };
    assert_eq!(e, vec![]);
    assert_eq!(
        used(BELL, "Bell", "bell", Bytes::default().int(0).done()),
        Bytes::default().int(7).done()
    );
}

/// `self` is the component as `entity.Door` is: kept in a var of the component's
/// type, and in a var or a list of a trait it offers.
#[test]
fn self_is_kept_as_the_component_and_as_a_thing() {
    let src = "trait Chime {
    fn ring() -> int
}

component Door: Chime {
    var kept: Door? = none
    var chime: Chime? = none
    var chimes: [Chime] = []
    var n = 0

    fn ring() -> int => 2

    on use(by: Entity) {
        kept = self
        chime = self
        chimes.add(self)
        let me = self
        if let k = kept {
            n = 1
        }
    }
}
";
    let Some(e) = errors(src) else { return };
    assert_eq!(e, vec![]);
}

/// What `self` isn't: a way to a member (P0204), a trait its component doesn't
/// offer (P0301), or anything in code with no component of its own: a top-level
/// function's, client code's (P0204).
#[test]
fn what_self_isnt() {
    let src = "trait Chime {
    fn ring() -> int
}

trait Glow {
    fn shine() -> int
}

fn alone() -> int {
    let x = self
    return 1
}

component Lamp: Chime {
    var lit = 0

    fn ring() -> int => 2

    fn show(g: Glow) -> int => g.shine()

    on use(by: Entity) {
        lit = self.lit + 1
        lit = self.ring()
        lit = show(self)
    }
}

client component Shade {
    fn look() -> int {
        let me = self
        return 1
    }
}
";
    let Some(e) = errors(src) else { return };
    let codes: Vec<_> = e.iter().map(|(c, l)| (*c, *l)).collect();
    assert_eq!(
        codes,
        vec![
            ("P0204", 10),
            ("P0204", 22),
            ("P0204", 23),
            ("P0301", 24),
            ("P0204", 30),
        ],
        "{e:#?}"
    );
}
