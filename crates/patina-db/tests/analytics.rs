//! TIER-2 A4: `analytics.emit("name", key: value, …)`, checked at build and compiled
//! to one call of `manifold:core/analytics` `emit`, from server and client code.
//! Fails without an engine.

mod review_backend_support;

use review_backend_support::*;

/// The first error building `src` alone: its code and words.
fn refused(src: &str) -> (&'static str, String) {
    let backend = backend().expect("an engine");
    first_error(&build(&backend, &[("mod.pta", src)]))
}

/// The imports of the module `src` builds to, as `interface#function`.
fn imports(src: &str) -> Vec<String> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect()
}

fn on_tick(body: &str) -> String {
    format!(
        "component Waves {{\n    var wave = 3\n    on every 1s {{\n        {body}\n    }}\n}}\n"
    )
}

#[test]
fn an_event_is_one_emit_from_either_side() {
    let src = format!(
        "{}\nclient component Shop {{\n    on frame {{\n        analytics.emit(\"shop.open\", tab: \"towers\")\n    }}\n}}\n",
        on_tick(
            "analytics.emit(\"wave.end\", wave: wave, won: true, left: 2.5s, gold: 1.5, who: \"bo\")"
        )
    );
    let emits: Vec<String> = imports(&src)
        .into_iter()
        .filter(|i| i.contains("core/analytics"))
        .collect();
    assert_eq!(emits.len(), 1, "one import of emit: {emits:?}");
    assert!(emits[0].ends_with("#emit"), "{emits:?}");
}

#[test]
fn an_events_name_and_fields_are_checked_at_build() {
    for (call, code) in [
        // The name: written out, of the engine's characters.
        ("analytics.emit(name, wave: 1)", "P0886"),
        ("analytics.emit(\"Wave End\", wave: 1)", "P0886"),
        ("analytics.emit(wave: 1)", "P0886"),
        // Each field: labelled with a key of the engine's characters, once.
        ("analytics.emit(\"wave.end\", wave)", "P0887"),
        ("analytics.emit(\"wave.end\", Wave: 1)", "P0887"),
        ("analytics.emit(\"wave.end\", wave: 1, wave: 2)", "P0887"),
        // A field's value is a scalar.
        ("analytics.emit(\"wave.end\", at: entity)", "P0888"),
    ] {
        let src = on_tick(&format!("let name = \"x\"\n        {call}"));
        let (got, words) = refused(&src);
        assert_eq!(got, code, "`{call}`: {words}");
    }
    let many: Vec<String> = (0..33).map(|k| format!("f{k}: {k}")).collect();
    let src = on_tick(&format!(
        "analytics.emit(\"wave.end\", {})",
        many.join(", ")
    ));
    assert_eq!(refused(&src).0, "P0887", "33 fields");
}
