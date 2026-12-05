//! Decision proofs, round 6 (unit r6/proofs-2): parts of "Mods working together" the
//! compiler decides, each built from strings against Manifold's real host bundle.
//! Without an engine each test passes without building.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use patina_manifold::decls::type_id;
use review_backend_support::*;

/// A provider with a trait that has an event, and a component offering it.
const BELTS: &str = "pub trait Freezable {
    fn freeze(length: time) acts
    event thawed()
}

pub component Conveyor: Freezable {
    var frozen_for = 0s

    fn freeze(length: time) acts {
        frozen_for = length
    }
}
";

fn belts(backend: &Arc<Backend>) -> patina_sema::Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/belts.pta", BELTS.to_string());
    let b = db.build("belts", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the provider builds: {errors:#?}");
    db.interface("belts")
}

/// The dependent `game` of `text`, built against `backend` with the provider's surface
/// (made against the full engine), `optional` its optional dependencies.
fn dependent(backend: &Arc<Backend>, text: &str, optional: &[&str]) -> Build {
    let full = review_backend_support::backend().expect("an engine");
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(vec![belts(&full)]);
    db.set_optional_deps(optional.iter().map(|s| s.to_string()).collect());
    db.build("game", &Default::default())
}

fn messages(b: &Build) -> Vec<String> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.clone())
        .collect()
}

/// A kept thing's offer is the offering component's type id, the `fnv1a` of its key,
/// never the key's text [decided by the owner, 2026-11-20]: a component that keeps
/// itself as a thing of the trait it offers saves `type_id("game:stove")` in the var.
#[test]
fn a_kept_things_offer_is_saved_as_its_components_type_id() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "stove.pta",
            "trait Hot {
    fn heat() -> int
}

component Stove: Hot {
    var me: Hot? = none

    fn heat() -> int {
        return 3
    }

    on use(by) {
        me = self
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("stove")), Bytes::default().byte(0).done());
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Stove", "use", (4, 40), (5, 50)).unwrap();
    let saved = run.host().parts[&(4, part("stove"))].clone();
    let offer = type_id("game:stove");
    assert_eq!(
        offer,
        patina_host::fnv1a(b"game:stove", patina_host::FNV_OFFSET)
    );
    // `some`, the entity case, then the offer: the type id, not the key's text.
    let head = Bytes::default().byte(1).uint(0).uint(offer).done();
    assert!(saved.starts_with(&head), "{saved:?} starts {head:?}");
    assert!(
        !saved.windows(b"stove".len()).any(|w| w == b"stove"),
        "no key text: {saved:?}"
    );
}

/// A host bit at or past the engine's shift would read as an entity kind, so it is
/// refused at build in words, never masked off [host-kinds-wide]: a component's
/// catch-up is host bit 33, which an engine before `host_kinds_wide` (entity kinds
/// from bit 32) can't carry.
#[test]
fn a_host_bit_past_the_shift_is_refused_in_words() {
    let Some(narrow) = without(&["host_kinds_wide"]) else {
        return;
    };
    let b = build(
        &narrow,
        &[(
            "hive.pta",
            "component Hive {
    var n = 0

    on every 1s {
        n += 1
    }

    on catch_up(missed: int, away: time) {
        n += missed
    }
}
",
        )],
    );
    let (_, message) = first_error(&b);
    assert!(
        message.contains("hears a host event past bit 31")
            && message.contains("`host_kinds_wide` widens it to 64"),
        "{message}"
    );
    // The same mod builds against the engine that has it.
    let wide = backend().expect("an engine");
    linked(build(
        &wide,
        &[(
            "hive.pta",
            "component Hive {
    var n = 0

    on every 1s {
        n += 1
    }

    on catch_up(missed: int, away: time) {
        n += missed
    }
}
",
        )],
    ));
}

/// Each import a crossmod-1 engine feature brings is refused in plain words against an
/// engine without it: `if mod` without `mod_loaded`, `entity.Trait?` without
/// `offering_on`, a trait's event heard without `trait_events`; and there an `emit` of
/// a trait's event raises the component's own event only [crossmod-1 E1, E2, E6].
#[test]
fn an_engine_without_a_crossmod_feature_refuses_its_import_in_words() {
    let Some(full) = backend() else { return };
    let cases = [
        (
            "mod_loaded",
            "component Station {
    var n = 0

    on use(by: Player) {
        if mod belts {
            n += 1
        }
    }
}
",
            &["belts"][..],
            "can't say whether a mod is loaded (`mod_loaded`",
        ),
        (
            "offering_on",
            "component Freezer {
    var frozen = 0

    on use(by: Player) {
        if let f = entity.Freezable? {
            f.freeze(2s)
            frozen += 1
        }
    }
}
",
            &[][..],
            "can't ask one entity for a trait's thing (`offering_on`",
        ),
        (
            "trait_events",
            "component Listener {
    var heard = 0

    on Freezable.thawed(thing: Freezable) {
        heard += 1
    }
}
",
            &[][..],
            "carries no trait's event to another mod (`trait_events`",
        ),
    ];
    for (flag, text, optional, words) in cases {
        // Against the engine that has it, it builds.
        let b = dependent(&full, text, optional);
        assert!(messages(&b).is_empty(), "{flag}: {:#?}", messages(&b));
        let older = without(&[flag]).expect("an engine");
        let b = dependent(&older, text, optional);
        assert!(
            messages(&b).iter().any(|m| m.contains(words)),
            "{flag}: {:#?}",
            b.diagnostics
        );
    }
    // An offerer's `emit` of the trait's event: raised for other mods with
    // `trait_events`, the component's own event only without it.
    let ice = "component Ice: Freezable {
    var cold = 0s

    fn freeze(length: time) acts {
        cold = length
        emit thawed
    }
}
";
    let raises = |backend: &Arc<Backend>| {
        let linked = linked(dependent(backend, ice, &[]));
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name == "patina.emit_trait.Ice.thawed")
    };
    assert!(raises(&full), "raised as the trait's event");
    assert!(
        !raises(&without(&["trait_events"]).unwrap()),
        "the component's own event only"
    );
}

/// A function is summarised by what it touches, closed over what it calls [decided
/// under the owner's delegation, 2026-11-14]: a `pub fn` that only calls a helper
/// declares the helper's write, and one that calls a reader declares no write.
#[test]
fn a_functions_summary_is_closed_over_what_it_calls() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "dial.pta",
            "pub component Dial {
    var turns = 0
    var looks = 0

    pub fn turn() {
        bump()
    }

    pub fn glance() -> int {
        return peek()
    }

    fn bump() {
        turns += 1
    }

    fn peek() -> int {
        return looks
    }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let functions = items(at(&decls, "calls.functions"));
    let named = |suffix: &str| {
        functions
            .iter()
            .find(|f| text(at(f, "name")).ends_with(suffix))
            .unwrap_or_else(|| {
                panic!(
                    "{suffix}: {:?}",
                    functions
                        .iter()
                        .map(|f| text(at(f, "name")))
                        .collect::<Vec<_>>()
                )
            })
    };
    let turn = named("Dial.turn");
    assert_eq!(
        items(at(turn, "access.write_components")),
        [patina_host::Value::Uint(part("dial"))],
        "the helper's write is turn's: {turn:?}"
    );
    let glance = named("Dial.glance");
    assert!(
        items(at(glance, "access.write_components")).is_empty(),
        "a reader's call writes nothing: {glance:?}"
    );
    assert!(
        items(at(glance, "access.read_components"))
            .contains(&patina_host::Value::Uint(part("dial"))),
        "{glance:?}"
    );
}
