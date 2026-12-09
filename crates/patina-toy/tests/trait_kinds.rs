//! A trait's kind is its declaration's (stage 41): `value trait Shape` holds a struct's
//! value, any other trait a thing found in the world, and every mod reads it alike,
//! from the trait's own declaration or its interface. A struct offers only a value
//! trait (P0436), and a value is never held where a thing is, nor a thing where a
//! value is (P0437).

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::Db;
use patina_sema::interface::Interface;
use patina_toy::ToyHost;

fn backend() -> Arc<dyn HostBackend> {
    ToyHost.backend() as Arc<dyn HostBackend>
}

/// The interface the toy writes for mod `id` of one script.
fn written(id: &str, script: &str) -> Interface {
    let mut db = Db::new(backend());
    db.set_file("scripts/a.pta", script.to_string());
    let built = db.check(id, &ShapeLedger::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{id} builds: {errors:?}");
    db.interface(id)
}

/// Each error mod `id` of `script` gets, against the interfaces `deps`: its code, its
/// message and its help, joined by ` | `.
fn errors(id: &str, deps: Vec<Interface>, script: &str) -> Vec<String> {
    let mut db = Db::new(backend());
    db.set_interfaces(deps);
    db.set_file("scripts/a.pta", script.to_string());
    db.check(id, &ShapeLedger::default())
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            let mut line = format!("{} {}", d.code, d.message);
            if let Some(h) = &d.help {
                line.push_str(" | ");
                line.push_str(h);
            }
            line
        })
        .collect()
}

/// A mod that declares a trait and no struct offering it, and a function taking it.
fn shapes(kind: &str) -> String {
    format!(
        "pub {kind} Shape {{
    fn area() -> int
}}

pub actor Ruler {{
    pub fn measure(s: Shape) -> int => s.area()
}}
"
    )
}

const SHOP: &str = "pub struct Tile: Shape {
    side: int

    fn area() -> int => side * side
}

actor Gauge {
    needs ruler: Ruler

    fn check() -> int => ruler.measure(Tile(side: 3))
}
";

#[test]
fn a_value_traits_kind_is_on_its_interface() {
    let iface = written("shapes", &shapes("value trait"));
    assert!(
        iface.text.contains("pub value trait Shape {"),
        "{}",
        iface.text
    );
    let thing = written("shapes", &shapes("trait"));
    assert!(
        thing.text.contains("pub trait Shape {") && !thing.text.contains("value trait"),
        "{}",
        thing.text
    );
}

/// The defect stage 40 found: `shapes` has no struct offering `Shape`, and a
/// dependent's does. With the kind declared, both read the trait alike.
#[test]
fn a_value_trait_with_no_struct_of_its_mods_takes_a_dependents_struct() {
    let found = errors(
        "shop",
        vec![written("shapes", &shapes("value trait"))],
        SHOP,
    );
    assert!(found.is_empty(), "{found:?}");
}

/// The same dependent against a trait of things is refused where its struct offers
/// the trait, and where it passes the struct: before stage 41 it built, read the
/// trait as a value, and its call faulted when it ran.
#[test]
fn a_dependents_struct_offering_a_trait_of_things_is_refused() {
    let found = errors("shop", vec![written("shapes", &shapes("trait"))], SHOP);
    assert_eq!(
        found,
        [
            "P0436 `Tile` can't offer `Shape`: it is a trait of things, which units offer, and a struct is a value | `shapes` declares `Shape` a trait of things; a struct offers only a `value trait`",
            "P0437 A struct can't be held as a `Shape`: `Shape` is a trait of things, so it holds only a thing found in the world. | A `Shape` here is an entity's actor that offers it, as `world.all(Shape)` finds them.",
        ]
    );
}

#[test]
fn a_struct_offering_its_own_mods_trait_of_things_is_told_to_declare_it_a_value() {
    let found = errors(
        "game",
        Vec::new(),
        "trait Hot {
    fn heat() -> int
}

struct Ember: Hot {
    glow: int

    fn heat() -> int => glow
}
",
    );
    assert_eq!(
        found,
        [
            "P0436 `Ember` can't offer `Hot`: it is a trait of things, which units offer, and a struct is a value | declare it `value trait Hot`: structs offer it, and what holds a `Hot` holds a struct's value"
        ]
    );
}

#[test]
fn a_thing_is_refused_where_a_value_trait_is_held() {
    let found = errors(
        "shop",
        vec![written("shapes", &shapes("value trait"))],
        "pub actor Plot: Shape {
    fn area() -> int => 7
}

actor Gauge {
    needs ruler: Ruler

    fn check() -> int {
        var sum = 0
        for s in world.all(Shape) {
            sum += ruler.measure(s)
        }
        return sum
    }
}
",
    );
    assert_eq!(
        found,
        [
            "P0437 A thing found in the world can't be held as a `Shape`: `Shape` is a value trait, so it holds a struct's value. | Call the thing through the trait where it is found, or hold a struct that offers `Shape`."
        ]
    );
}

/// A unit may offer a value trait: it is found through it, and called through it, as
/// a thing.
#[test]
fn a_unit_offers_a_value_trait_and_is_found_through_it() {
    let found = errors(
        "shop",
        vec![written("shapes", &shapes("value trait"))],
        "pub actor Plot: Shape {
    fn area() -> int => 7
}

actor Gauge {
    fn check() -> int {
        var sum = 0
        for s in world.all(Shape) {
            sum += s.area()
        }
        return sum
    }
}
",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// A thing passed where a trait of things is held is what the trait holds, from
/// another mod too.
#[test]
fn a_thing_is_held_where_a_trait_of_things_is() {
    let found = errors(
        "shop",
        vec![written("shapes", &shapes("trait"))],
        "pub actor Plot: Shape {
    fn area() -> int => 7
}

actor Gauge {
    needs ruler: Ruler

    fn check() -> int {
        var sum = 0
        for s in world.all(Shape) {
            sum += ruler.measure(s)
        }
        return sum
    }
}
",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// `value` is the one word a trait takes.
#[test]
fn a_trait_takes_no_other_modifier() {
    let found = errors(
        "game",
        Vec::new(),
        "unique trait Hot {\n    fn heat() -> int\n}\n",
    );
    assert!(
        found
            .iter()
            .any(|f| f.contains("`unique` can't mark a trait")),
        "{found:?}"
    );
}
