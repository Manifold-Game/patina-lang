//! lists-seams S7: a list function over entities whose closure reads one var of one of
//! the mod's components reads that var for every entity at once (`patina.bulk.<getter>`,
//! through its part's shared entry `patina.bulk.part.<part>`), and a closure that does
//! anything else stays a read an item. Fails without an engine.

mod review_backend_support;

use review_backend_support::*;

const WORLD: &str = "component Health {
    sync var current = 10
    sync var armour = 2
    var spite = 0
}

component Probe {
    sync var n = 0
    var limit = 3

    on use(by: Player) {
        let foes = entity.nearby(Health, within: 5m)
BODY    }
}
";

fn linked_of(body: &str) -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    let src = WORLD.replace("BODY", body);
    Some(linked(build(&backend, &[("p.pta", &src)])))
}

fn has(linked: &patina_manifold::Linked, name: &str) -> bool {
    linked.pir.function(name).is_some()
}

fn calls(linked: &patina_manifold::Linked, f: &str, callee: &str) -> bool {
    patina_ir::print::function(linked.pir.function(f).unwrap()).contains(callee)
}

#[test]
fn a_closure_reading_one_var_reads_it_for_every_entity_at_once() {
    for (what, body) in [
        (
            "max_by",
            "        if let a = foes.max_by(x => x.Health.current) {\n            n += 1\n        }\n",
        ),
        (
            "min_by",
            "        if let a = foes.min_by(x => x.Health.current) {\n            n += 1\n        }\n",
        ),
        (
            "any",
            "        if foes.any(x => x.Health.current > limit) {\n            n += 1\n        }\n",
        ),
        (
            "filter",
            "        n += foes.filter(x => x.Health.current > 0).count\n",
        ),
        (
            "count",
            "        n += foes.count(x => x.Health.current > 0)\n",
        ),
        (
            "sort_by",
            "        if let a = foes.sort_by(x => x.Health.current).first {\n            n += 1\n        }\n",
        ),
        (
            "map",
            "        n += foes.map(x => x.Health.current * 2).count\n",
        ),
    ] {
        let Some(linked) = linked_of(body) else {
            return;
        };
        assert!(has(&linked, "patina.bulk.Health.current#get"), "{what}");
        assert!(
            has(&linked, "patina.bulk.part.game:health--public"),
            "{what}: the part's shared entry"
        );
        assert!(
            calls(&linked, "Probe.use", "patina.bulk.Health.current#get"),
            "{what}"
        );
        assert!(
            !calls(&linked, "Probe.use", "patina.remote.Health.current#get"),
            "{what}: no read an item left in the handler"
        );
    }
}

/// Two vars of one part share its entry; a var of another part has its own.
#[test]
fn the_vars_of_a_part_share_its_entry() {
    let Some(linked) = linked_of(
        "        if let a = foes.max_by(x => x.Health.current) {\n            n += 1\n        }\n        if let b = foes.max_by(x => x.Health.armour) {\n            n += 2\n        }\n        if let c = foes.max_by(x => x.Health.spite) {\n            n += 3\n        }\n",
    ) else {
        return;
    };
    let shared: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.starts_with("patina.bulk.part."))
        .collect();
    assert_eq!(shared.len(), 2, "{shared:?}");
    for getter in ["current", "armour", "spite"] {
        assert!(
            has(&linked, &format!("patina.bulk.Health.{getter}#get")),
            "{getter}"
        );
    }
}

/// What stays a read an item: a closure that reads two vars, calls a function, or
/// reads a var of an entity other than its item.
#[test]
fn a_closure_that_does_more_reads_an_item() {
    for body in [
        "        if let a = foes.max_by(x => x.Health.current + x.Health.armour) {\n            n += 1\n        }\n",
        "        if let a = foes.max_by(x => x.Health.current + entity.Health.current) {\n            n += 1\n        }\n",
    ] {
        let Some(linked) = linked_of(body) else {
            return;
        };
        assert!(
            !linked
                .pir
                .functions
                .iter()
                .any(|f| f.name.starts_with("patina.bulk.")),
            "{body}"
        );
    }
}
