//! The handler mask's two halves (`specs/host-kinds-wide-compiler.brief.md`): host-event
//! kinds below the engine's `ENTITY_KINDS_SHIFT`, entity-event kinds from it. An engine
//! with `host_kinds_wide` (declarations v17) starts entity kinds at bit 64 and gives a
//! trait's event a host bit of its own, 32; one without starts them at 32 and hands a
//! trait's events to the script events' bit. Each test holds against both. Fails
//! without an engine.

mod review_backend_support;

use review_backend_support::*;

/// A component that hears an entity event (`use`) and a host event (a request).
const LEVER: &str = "component Lever {
    var pulls = 0
    var asks = 0

    on use(other) {
        pulls += 1
    }

    on request ask(player: Player) {
        asks += 1
    }
}
";

fn wide(backend: &patina_manifold::Backend) -> bool {
    backend.bundle.description.features.get("host_kinds_wide") == Some(&true)
}

#[test]
fn a_handlers_entity_kinds_start_where_the_engine_says() {
    let backend = backend().expect("an engine");
    let shift = entity_shift(&backend);
    assert_eq!(shift, if wide(&backend) { 64 } else { 32 });
    // The declarations' version is the contract's: 17 is the wide layout.
    let version = backend.bundle.schemas.payloads["mod-declarations"]
        .envelope
        .expect("an envelope payload");
    assert_eq!(version >= 17, wide(&backend), "v{version}");

    let linked = linked(build(&backend, &[("lever.pta", LEVER)]));
    let decls = declared(&backend, &linked);
    let handlers = items(at(&decls, "script.handlers"));
    let entity = handlers
        .iter()
        .find(|h| text(at(h, "system")) == "entity_events")
        .expect("the entity system");
    let kinds = mask(at(entity, "kinds"));
    let host = kinds & ((1u128 << shift) - 1);
    let request = backend.resolved.request_event.expect("requests");
    assert_eq!(
        host,
        1u128 << request,
        "the request, a host kind: {kinds:#x}"
    );
    assert_eq!(
        kinds >> shift,
        1u128 << backend.resolved.interacted_bit,
        "the use, an entity kind from bit {shift}: {kinds:#x}"
    );
    // The scope's row covers the entity kinds, unshifted.
    let scopes = items(at(&decls, "script.handler_scopes"));
    let rows: u64 = items(at(&scopes[0], "entity"))
        .iter()
        .map(|e| uint(at(e, "kinds")))
        .fold(0, |a, b| a | b);
    assert_eq!(u128::from(rows), kinds >> shift);
}

#[test]
fn a_traits_event_has_the_bit_the_engine_gives_it() {
    let backend = backend().expect("an engine");
    let (variant, bit) = backend
        .resolved
        .trait_event
        .expect("this engine carries a trait's events");
    assert_eq!(
        variant,
        backend
            .bundle
            .schemas
            .variant("HostEvent", "TraitEvent")
            .unwrap()
            .index
    );
    let script = backend.resolved.script_event.expect("script events");
    if wide(&backend) {
        assert_eq!(bit, 32, "its own host bit");
        assert_ne!(bit, script);
    } else {
        assert_eq!(bit, script, "heard by the script events' bit");
    }
}

#[test]
fn only_entity_kinds_reach_past_the_shift() {
    // A mod with handlers of three systems: the entity system's (an entity kind),
    // the world's and client code's (host kinds): only the first reaches past the
    // shift.
    let backend = backend().expect("an engine");
    let shift = entity_shift(&backend);
    let linked = linked(build(
        &backend,
        &[(
            "all.pta",
            "component Hero {
    sync var level = 1
    sync event leveled_up(level: int)
    var dawns = 0

    on use(other) {
        level += 1
        emit leveled_up(level)
    }

    on dawn {
        dawns += 1
    }
}

client component HeroLook {
    needs hero: Hero
    var seen = 0

    on hero.leveled_up(level: int) {
        seen = level
    }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let handlers = items(at(&decls, "script.handlers"));
    let systems: Vec<&str> = handlers.iter().map(|h| text(at(h, "system"))).collect();
    assert!(
        systems.len() >= 3,
        "the entity, world and client systems: {systems:?}"
    );
    for h in handlers {
        let kinds = mask(at(h, "kinds"));
        let entity_part = kinds >> shift;
        match text(at(h, "system")) {
            // The use: one entity kind, and no host kind besides.
            "entity_events" => assert_eq!(
                entity_part,
                1u128 << backend.resolved.interacted_bit,
                "{kinds:#x}"
            ),
            // The world's dawn and client code's synced event: host kinds only.
            other => {
                assert_eq!(entity_part, 0, "{other}: {kinds:#x}");
                assert_ne!(kinds, 0, "{other}");
            }
        }
    }
}
