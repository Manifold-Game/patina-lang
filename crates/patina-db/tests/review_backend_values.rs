//! Starting values and parts an entity lacks (review findings BK3 and BK7): what a
//! var starts as in the frame, in the bytes the mod declares, and after the part
//! codec has carried it must be one value; and a part the entity does not carry yet
//! starts from its declared values and is added when code changes it. Run against
//! a scripted host. Fails without an engine.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const HOLDER: &str = "enum Phase { waiting, playing }

component Flag {
    var seen = 0
    sync var holder: Phase? = none
    sync var next: Phase? = Phase.playing
    sync var unset: Phase?
    sync var anchor: Vec3? = none
    sync var rounds: Task? = none

    on use(other) {
        if let h = holder { seen += 1 } else { seen += 100 }
        if let n = next { seen += 1000 }
        if let u = unset { seen += 10000 }
        if let a = anchor { seen += 100000 }
        holder = .playing
    }
}
";

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// BK3: an `Enum?` var was declared to the engine as an int and started as the
/// enum's first case. It is an `Option` of the enum, and a fresh entity, given the
/// bytes the mod declares, reads `none`.
#[test]
fn bk3_an_optional_enum_starts_as_none_and_is_declared_as_one() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("flag.pta", HOLDER)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "flag--public");
    let phase = |v: &Value| match v {
        Value::Variant(name, Some(inner)) if name == "Option" => {
            matches!(&**inner, Value::Variant(n, _) if n == "Enum")
        }
        _ => false,
    };
    for name in ["holder", "next", "unset"] {
        let kind = &schema.iter().find(|(n, _)| n == name).unwrap().1;
        assert!(phase(kind), "`{name}` is declared {kind:?}");
    }
    // A fresh entity: every part as the mod declares it.
    let fresh = default_of(&decls, "flag--public");
    // holder none, next some(playing), unset none, anchor none, rounds none.
    assert_eq!(fresh, [0, 1, 1, 0, 0, 0], "the declared default");
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("flag")), default_of(&decls, "flag"));
    h.parts.insert((4, part("flag--public")), fresh);
    let mut run = Run::new(&linked, h);
    run.dispatch("Flag", "use", (4, 40), (5, 50)).unwrap();
    // `holder` and `unset` are none, `next` is there, `anchor` is none.
    assert_eq!(run.host().parts[&(4, part("flag"))], seen(1100));
    // `holder = .playing` travels as a tag and the case.
    assert_eq!(
        run.host().parts[&(4, part("flag--public"))],
        [1, 1, 1, 1, 0, 0, 0]
    );
    // And comes back as that case.
    run.dispatch("Flag", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(4, part("flag"))], seen(1100 + 1001));
}

/// BK7: with a part the entity does not carry, the frame held whatever the last
/// call left in memory. It holds the declared starting values.
#[test]
fn bk7_a_part_the_entity_lacks_reads_its_declared_values() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("flag.pta", HOLDER)]));
    let mut h = Scripted::new();
    // Entity 3 carries everything, with every optional there: its run leaves the
    // heap full of values that are not `none`.
    h.parts.insert((3, part("flag")), seen(0));
    h.parts.insert(
        (3, part("flag--public")),
        Bytes::default()
            .byte(1)
            .uint(1)
            .byte(1)
            .uint(1)
            .byte(1)
            .uint(1)
            .byte(1)
            .float(7.0)
            .float(8.0)
            .float(9.0)
            // `rounds`, a task, there: as an `Option` where a screen reads it (R9-4).
            .byte(1)
            .int(55)
            .done(),
    );
    // Entity 4 carries only the base part.
    h.parts.insert((4, part("flag")), seen(0));
    let mut run = Run::new(&linked, h);
    run.dispatch("Flag", "use", (3, 30), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(3, part("flag"))], seen(111_001));
    run.dispatch("Flag", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("flag"))],
        seen(1100),
        "holder, unset and anchor are none, next is there"
    );
}

/// BK7, the other half (decided: insert): a var of a part the entity lacks did not
/// stick, because a write to a missing part is dropped. The part is inserted when
/// code changes it, and the next run reads it.
#[test]
fn bk7_a_change_to_a_part_the_entity_lacks_inserts_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "tally.pta",
            "component Tally {
    var uses = 0
    sync var shown = 0
    on use(other) {
        uses += 1
        shown += 5
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.parts.insert((4, part("tally")), seen(0));
    let mut run = Run::new(&linked, h);
    run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    let public = run.host().written(4, part("tally--public"));
    assert_eq!(public.len(), 1);
    assert!(
        public[0].insert,
        "the missing part is inserted, not written"
    );
    assert_eq!(public[0].bytes, seen(5));
    // The part the entity has is written as before.
    assert!(!run.host().written(4, part("tally"))[0].insert);
    run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().parts[&(4, part("tally--public"))], seen(10));
    assert_eq!(run.host().writes.iter().filter(|w| w.insert).count(), 1);
}

/// The player's machine only predicts: it never adds a part to a body.
#[test]
fn bk7_the_players_machine_never_inserts() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "quick.pta",
            "component Quick {
    sync var casts = 0
    let reach = 4m
    predicted on press(@game:cast) { casts += 1 }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.server = false;
    // The synced part has not reached this machine yet; the settings have.
    h.parts.insert(
        (7, part("quick--settings")),
        Bytes::default().float(4.0).done(),
    );
    let mut run = Run::new(&linked, h);
    run.predicted("Quick.press@game:cast", 7, Trigger::Press)
        .unwrap();
    let writes = run.host().writes.clone();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert!(!writes[0].insert);
}

/// BK7, upgrades: an upgrade's frame was raw heap filled only where a starting
/// value had a rule, so its `none` vars read whatever was there. It comes zeroed
/// from where every run's frames do.
#[test]
fn bk7_an_upgrades_frame_is_allocated_as_every_frame_is() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "kept.pta",
            "enum Phase { waiting, playing }

component Kept {
    var total = 0
    var holder: Phase? = none
    upgrade(old) {
        total = 1
    }
    on use(other) { total += 1 }
}
",
        )],
    ));
    let f = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name == "patina.upgrade.Kept")
        .expect("the upgrade's entry");
    let text = patina_ir::print::function(f);
    assert!(text.contains("patina.frames.table"), "{text}");
    assert!(text.contains("patina.frames.new"), "{text}");
    // `holder` starts as none: -1, stored by the one definition.
    assert!(text.contains("-1i32"), "{text}");
}
