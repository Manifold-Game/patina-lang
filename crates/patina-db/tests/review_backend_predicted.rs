//! Predicted entries, run (review findings P1, P2, P4, P9, P10, P11 and the frost
//! failure of 2026-11-13): the linked module's predicted entry is called as the
//! engine calls it, on the player's machine and on the server, against a scripted
//! host that writes down every import. Fails without an engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn cooldown() -> String {
    read("crates/patina-db/tests/fixtures/cooldown.pta")
}

fn effects() -> String {
    read("crates/patina-db/tests/fixtures/effects.pta")
}

fn staff() -> String {
    read("examples/scripts/12-frost-staff/frost_staff_predicted.pta")
}

const PRESSER: u64 = 7;

/// A host for the frost staff on body [`PRESSER`]: the staff and its cooldown with
/// their settings (two of the staff's are assets, held as dense ids), a cooldown
/// that is ready, and a trace that meets nothing.
fn staff_host(server: bool) -> Scripted {
    let mut h = Scripted::new();
    h.server = server;
    h.parts.insert((PRESSER, part("frost_staff")), vec![]);
    h.parts.insert(
        (PRESSER, part("frost_staff--settings")),
        Bytes::default().float(20.0).uint(3).uint(5).done(),
    );
    h.parts.insert((PRESSER, part("cooldown")), vec![]);
    h.parts.insert(
        (PRESSER, part("cooldown--settings")),
        Bytes::default().float(1.0).done(),
    );
    h.on("manifold:entity/predicted#cooldown-ready-of", |_, _| {
        Ok(vec![Val::I32(1)])
    });
    h.on("manifold:entity/entity#trace", ok);
    ref_of(&mut h);
    asset_keys(&mut h);
    h
}

/// `entity.asset-key`: ok(some(key)), a key made from the dense id.
fn asset_keys(h: &mut Scripted) {
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        let rp = args[3].i32() as u32;
        let key = format!("base:asset_{}", args[2].i32());
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, key.as_bytes());
        Ok(vec![])
    });
}

/// The frost staff's two asset settings (two effects) are each made their key when
/// code reads it, on either machine (criterion 4's C05). Its trace meets nothing
/// here, so the run returns before it reads either: neither is asked. (Until C05
/// every asset setting was asked when the frames opened, `[3, 5]` here; until the
/// second engine wave only the server answered `entity.asset-key`, and this test
/// pinned that a predicted run never asked outside `server { }`: the frost failure
/// of 2026-11-13.)
#[test]
fn a_predicted_entry_resolves_its_asset_settings_on_both_machines() {
    let Some(backend) = backend() else { return };
    let linked = staff_mod(&backend);
    for server in [false, true] {
        let mut run = Run::new(&linked, staff_host(server));
        run.predicted("FrostStaff.press@game:cast", PRESSER, Trigger::Press)
            .unwrap_or_else(|e| panic!("server {server}: {e:?}"));
        let asked = run.host().asked("manifold:entity/entity#asset-key");
        assert!(
            asked.is_empty(),
            "server {server}: no setting read, none asked: {asked:?}"
        );
        // The handler ran to its trace.
        assert_eq!(run.host().asked("manifold:entity/entity#trace").len(), 1);
    }
}

/// Ordinary server code still turns an asset setting's dense id into its key.
#[test]
fn a_server_handler_still_asks_an_asset_settings_key() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "chime.pta",
            "component Chime {
    let sound = @base:frost_cast
    sync var rung = 0

    on use(other) {
        rung += 1
        entity.play_sound(sound)
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.parts.insert((4, part("chime")), vec![]);
    h.parts
        .insert((4, part("chime--public")), Bytes::default().int(0).done());
    h.parts.insert(
        (4, part("chime--settings")),
        Bytes::default().uint(9).done(),
    );
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        assert_eq!(args[2], Val::I32(9), "the setting's dense id");
        let rp = args[3].i32() as u32;
        // ok(some("base:tuned_chime"))
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, b"base:tuned_chime");
        Ok(vec![])
    });
    let played = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let into = std::rc::Rc::clone(&played);
    h.on("manifold:audio/sound-events#emit", move |cx, args| {
        *into.borrow_mut() = cx.text(args[0], args[1]);
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Chime", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().asked("manifold:entity/entity#asset-key").len(),
        1
    );
    assert_eq!(*played.borrow(), "base:tuned_chime");
}

fn staff_mod(backend: &std::sync::Arc<patina_manifold::Backend>) -> patina_manifold::Linked {
    linked(build(
        backend,
        &[
            ("frost_staff.pta", &staff()),
            ("cooldown.pta", &cooldown()),
            ("effects.pta", &effects()),
        ],
    ))
}

/// P10: a predicted handler is called with the platform domains its function
/// declares, none by default, so entity calls were refused even inside
/// `server { }`. It declares what the mod's systems declare.
#[test]
fn p10_a_predicted_handler_declares_the_domains_a_system_has() {
    let Some(backend) = backend() else { return };
    // The staff beside a component with an ordinary handler, so the mod has a system.
    let linked = linked(build(
        &backend,
        &[
            ("frost_staff.pta", &staff()),
            ("cooldown.pta", &cooldown()),
            ("effects.pta", &effects()),
            (
                "post.pta",
                "component Post {
    sync var used = 0
    on use(other) { used += 1 }
}
",
            ),
        ],
    ));
    let decls = declared(&backend, &linked);
    let handlers = items(at(&decls, "script.predicted_handlers"));
    assert_eq!(handlers.len(), 1);
    let function = uint(at(&handlers[0], "function"));
    let domains = items(at(&decls, "script.function_domains"));
    assert_eq!(
        domains.len(),
        1,
        "one entry a predicted handler: {domains:?}"
    );
    assert_eq!(uint(at(&domains[0], "function")), function);
    let system = &items(at(&items(at(&decls, "server"))[0], "systems"))[0];
    assert_eq!(
        at(&domains[0], "domains"),
        at(system, "domains"),
        "the handler's domains are a system's"
    );
    assert!(!items(at(system, "domains")).is_empty());
}

/// The lasting id the scripted server gives body [`PRESSER`].
const LASTING: u64 = 777;

/// `entity.ref-of`: ok(some({ entity, id })).
fn ref_of(h: &mut Scripted) {
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, LASTING);
        Ok(vec![])
    });
}

/// P2: inside a predicted handler the component's lasting id was 0, so `emit` and
/// `start` in `server { }` acted on entity 0. The server's run now asks for the
/// body's id; the player's machine, where nothing can use it, does not.
#[test]
fn p2_a_server_block_emits_and_starts_on_the_pressers_body() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "f02.pta",
            "component F02 {
    sync var casts = 0
    sync var heard = 0
    event fired
    fn tick() { wait 1s }
    on fired { heard += 1 }
    predicted on press(@game:cast) {
        casts += 1
        server {
            emit fired
            start tick()
        }
    }
}
",
        )],
    ));
    let host = |server: bool| {
        let mut h = Scripted::new();
        h.server = server;
        h.parts.insert((PRESSER, part("f02")), vec![]);
        h.parts.insert(
            (PRESSER, part("f02--public")),
            Bytes::default().int(0).int(0).done(),
        );
        ref_of(&mut h);
        h.on("manifold:entity/messages#raise", ok);
        h.on("manifold:core/tasks#start", |cx, args| {
            let rp = args[2].i32() as u32;
            cx.u8(rp, 0);
            cx.u64(rp + 8, 31);
            Ok(vec![])
        });
        h
    };

    let mut run = Run::new(&linked, host(true));
    run.predicted("F02.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    let raised = run.host().asked("manifold:entity/messages#raise");
    assert_eq!(raised.len(), 1);
    assert_eq!(
        raised[0].args[0],
        Val::I64(LASTING as i64),
        "the event's entity"
    );
    let started = run.host().asked("manifold:core/tasks#start")[0]
        .args
        .clone();
    let spawn = run
        .m
        .mem
        .read(started[0].i32() as u32, started[1].i32() as u32)
        .unwrap()
        .to_vec();
    // `TaskSpawn` begins with its owner's lasting id.
    let mut want = Vec::new();
    varint(LASTING, &mut want);
    assert_eq!(&spawn[..want.len()], &want[..], "the task's owner");
    // The id is asked for inside a server block, where the server answers it.
    let asked = run.host().asked("manifold:entity/entity#ref-of");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].depth, 1);

    let mut run = Run::new(&linked, host(false));
    run.predicted("F02.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    assert!(run.host().asked("manifold:entity/entity#ref-of").is_empty());
    assert!(
        run.host()
            .asked("manifold:entity/messages#raise")
            .is_empty()
    );
}

const F01: &str = "component F01 {
    var total = 0
    sync var casts = 0
    predicted on press(@game:cast) {
        casts += 1
        server { total += 1 }
    }
}
";

/// P1: a component with a plain `var` could never predict. The player's machine
/// does not have the server-only part, and the entry wrote back every part the
/// entity lacked, which fails a predicted run there. A part is written only when it
/// differs from what the run started from.
#[test]
fn p1_the_pressers_run_writes_only_what_it_changed() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("f01.pta", F01)]));

    // The player's machine: the synced part only.
    let mut h = Scripted::new();
    h.server = false;
    h.parts.insert(
        (PRESSER, part("f01--public")),
        Bytes::default().int(4).done(),
    );
    let mut run = Run::new(&linked, h);
    run.predicted("F01.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    let writes = run.host().writes.clone();
    assert_eq!(writes.len(), 1, "one write, the synced part's: {writes:?}");
    assert_eq!(writes[0].type_id, part("f01--public"));
    assert_eq!(writes[0].bytes, Bytes::default().int(5).done());

    // The server: both parts, both changed.
    let mut h = Scripted::new();
    h.parts
        .insert((PRESSER, part("f01")), Bytes::default().int(10).done());
    h.parts.insert(
        (PRESSER, part("f01--public")),
        Bytes::default().int(4).done(),
    );
    ref_of(&mut h);
    let mut run = Run::new(&linked, h);
    run.predicted("F01.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    assert_eq!(
        run.host().parts[&(PRESSER, part("f01"))],
        Bytes::default().int(11).done()
    );
    assert_eq!(
        run.host().parts[&(PRESSER, part("f01--public"))],
        Bytes::default().int(5).done()
    );
}

/// A run that changes nothing writes nothing.
#[test]
fn p1_a_run_that_changes_nothing_writes_nothing() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "idle.pta",
            "component Idle {
    var seen = 0
    sync var shown = 0
    on use(other) { if seen > 5 { shown += 1 } }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("idle")), Bytes::default().int(0).done());
    h.parts
        .insert((4, part("idle--public")), Bytes::default().int(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Idle", "use", (4, 40), (5, 50)).unwrap();
    assert!(run.host().writes.is_empty(), "{:?}", run.host().writes);
}

/// P4: predicted code may change synced vars of the components its component
/// needs on the same body, so the handler's `writes` cover them: the parts the
/// engine lets the player's machine write outside `server { }`.
#[test]
fn p4_a_predicted_handlers_writes_cover_what_it_needs() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "f04.pta",
            "component Ammo {
    sync var rounds = 6
    var spent = 0
    let size = 6
    pub fn take() -> bool {
        if rounds == 0 { return false }
        rounds -= 1
        return true
    }
}
component F04 {
    needs ammo: Ammo
    sync var shots = 0
    predicted on press(@game:cast) {
        if !ammo.take() { return }
        shots += 1
    }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let handler = &items(at(&decls, "script.predicted_handlers"))[0];
    let writes: Vec<&str> = items(at(handler, "writes")).iter().map(text).collect();
    // Synced parts only: never a server-only part or settings.
    assert_eq!(writes, ["f04--public", "ammo--public"]);

    // And the player's machine writes exactly those two.
    let mut h = Scripted::new();
    h.server = false;
    h.parts.insert(
        (PRESSER, part("f04--public")),
        Bytes::default().int(0).done(),
    );
    h.parts.insert(
        (PRESSER, part("ammo--public")),
        Bytes::default().int(6).done(),
    );
    h.parts.insert(
        (PRESSER, part("ammo--settings")),
        Bytes::default().int(6).done(),
    );
    let mut run = Run::new(&linked, h);
    run.predicted("F04.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    let mut wrote: Vec<u64> = run.host().writes.iter().map(|w| w.type_id).collect();
    wrote.sort();
    let mut want = vec![part("f04--public"), part("ammo--public")];
    want.sort();
    assert_eq!(wrote, want);
    assert_eq!(
        run.host().parts[&(PRESSER, part("ammo--public"))],
        Bytes::default().int(5).done()
    );
}

/// `entity.trace`: ok(some([one hit at (1, 2, 3), 5 m away, on nothing])).
fn trace_hits(h: &mut Scripted) {
    h.on("manifold:entity/entity#trace", |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let mut hits = vec![1u8];
        for x in [1.0f64, 2.0, 3.0] {
            hits.extend_from_slice(&x.to_le_bytes());
        }
        for x in [0.0f32, 1.0, 0.0, 5.0] {
            hits.extend_from_slice(&x.to_le_bytes());
        }
        hits.extend_from_slice(&[0, 0, 0]);
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, &hits);
        Ok(vec![])
    });
}

/// P9: `play_cue` took the player's local cue whenever a predicted run was in
/// progress, so inside `server { }`, where the engine plays no local cue, a sound
/// the server decided on played for nobody. Inside a block it is the sound event
/// an ordinary server handler makes.
#[test]
fn p9_a_cue_inside_a_server_block_is_a_sound_event() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "caster.pta",
            "component Caster {
    sync var casts = 0
    predicted on press(@game:cast) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        casts += 1
        play_cue(@base:frost_cast, at: hit.point)
        server { play_cue(@base:frost_cast, at: hit.point) }
    }
}
",
        )],
    ));
    let host = |server: bool| {
        let mut h = Scripted::new();
        h.server = server;
        h.parts.insert((PRESSER, part("caster")), vec![]);
        h.parts.insert(
            (PRESSER, part("caster--public")),
            Bytes::default().int(0).done(),
        );
        trace_hits(&mut h);
        ref_of(&mut h);
        h.on("manifold:render/local-cues#play-sound", |_, _| {
            Ok(vec![Val::I64(0)])
        });
        h.on("manifold:audio/sound-events#emit", ok);
        h
    };
    const LOCAL: &str = "manifold:render/local-cues#play-sound";
    const EVENT: &str = "manifold:audio/sound-events#emit";

    let mut run = Run::new(&linked, host(true));
    run.predicted("Caster.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    let local = run.host().asked(LOCAL);
    assert_eq!(local.len(), 1, "the predicted cue, kept by the reaction");
    assert_eq!(local[0].depth, 0);
    let event = run.host().asked(EVENT);
    assert_eq!(event.len(), 1, "the server's cue is a sound event");
    assert_eq!(event[0].depth, 1);

    let mut run = Run::new(&linked, host(false));
    run.predicted("Caster.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    assert_eq!(run.host().asked(LOCAL).len(), 1);
    assert!(run.host().asked(EVENT).is_empty());
}

/// P11: a cooldown's time became ticks through an unclamped narrowing, so a
/// negative time (-2 s at 40 Hz) was a cooldown of 4,294,967,216 ticks. A time
/// below zero is no time, and one past the engine's range is its longest.
#[test]
fn p11_a_cooldowns_ticks_stay_in_range() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "quick.pta",
            "component Quick {
    sync var casts = 0
    let length = 1s
    let bonus = 3s
    let ages = 1000000000s
    predicted on press(@game:cast) {
        casts += 1
        entity.start_cooldown(\"short\", for: length - bonus)
        entity.start_cooldown(\"right\", for: length)
        entity.start_cooldown(\"long\", for: ages * 1000000.0)
    }
}
",
        )],
    ));
    let mut h = Scripted::new();
    h.server = false;
    h.parts.insert(
        (PRESSER, part("quick--public")),
        Bytes::default().int(0).done(),
    );
    h.parts.insert(
        (PRESSER, part("quick--settings")),
        Bytes::default().float(1.0).float(3.0).float(1e9).done(),
    );
    h.on("manifold:entity/predicted#start-cooldown-of", |_, _| {
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.predicted("Quick.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    let ticks: Vec<Val> = run
        .host()
        .asked("manifold:entity/predicted#start-cooldown-of")
        .iter()
        .map(|a| a.args[3])
        .collect();
    assert_eq!(ticks, [Val::I32(0), Val::I32(40), Val::I32(-1)]);
}

/// P6: a read only the server answers was accepted in predicted code outside
/// `server { }` (it would differ between the two machines, or fail the run). The
/// class comes from the host's description for a host member, and for what the
/// compiler makes itself (`world.players.count`) from the host function it calls.
#[test]
fn p6_server_only_reads_are_refused_in_predicted_code_outside_a_block() {
    let Some(backend) = backend() else { return };
    let with = |line: &str| {
        format!(
            "component F06 {{
    sync var casts = 0
    predicted on press(@game:cast) {{
        {line}
    }}
}}
"
        )
    };
    for line in [
        "if world.players.count >= 2 { casts += 1 }",
        "if entity.has_tag(@base:tag/opens_doors) { casts += 1 }",
    ] {
        let b = build(&backend, &[("f06.pta", &with(line))]);
        let (code, message) = first_error(&b);
        assert!(
            code.starts_with("P08"),
            "`{line}` should be refused in predicted code, got {code}: {message}"
        );
        assert!(b.linked.is_none());
        // Inside a block it is the server's to ask.
        let inside = with(&format!(
            "casts += 1\n        server {{ {} }}",
            line.replace("casts += 1", "")
        ));
        let b = build(&backend, &[("f06.pta", &inside)]);
        let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
        assert!(errors.is_empty(), "`{line}` inside a block: {errors:?}");
    }
}

/// Every predicted entry of a linked module: its qualified name and what triggers
/// it.
fn entries(linked: &patina_manifold::Linked) -> Vec<(String, Trigger)> {
    linked
        .pir
        .functions
        .iter()
        .filter(|f| f.params.len() == 3)
        .filter_map(|f| f.name.strip_prefix("patina.predicted."))
        .map(|q| {
            let trigger = if q.contains(".release@") {
                Trigger::Release { held: 60 }
            } else if q.contains("motion.ended") {
                Trigger::MotionEnded { reason: 1 }
            } else {
                Trigger::Press
            };
            (q.to_string(), trigger)
        })
        .collect()
}

/// The rule the frost failure broke, for the whole backend: on no path that runs
/// in a predicted entry outside `server { }` does the generated code call a host
/// function the engine refuses there (class `server`, or none). Every predicted
/// handler of the grapple, the frost staff and this file's cases is run on both
/// machines, and each import made outside a block is looked up in the engine's own
/// description.
#[test]
fn predicted_code_outside_a_block_calls_only_what_both_machines_answer() {
    let Some(backend) = backend() else { return };
    let classes = Classes::read(&engine().unwrap());
    let grapple = [
        (
            "grapple.pta",
            read("examples/scripts/08-grapple/grapple.pta"),
        ),
        ("pull.pta", read("crates/patina-db/tests/fixtures/pull.pta")),
        (
            "cooldown.pta",
            read("crates/patina-db/tests/fixtures/cooldown.pta"),
        ),
    ];
    let staff = [
        ("frost_staff.pta", staff()),
        ("cooldown.pta", cooldown()),
        ("effects.pta", effects()),
    ];
    let others = [(
        "others.pta",
        format!(
            "{F01}
component F02 {{
    sync var casts = 0
    sync var heard = 0
    let chime = @base:frost_cast
    event fired
    fn tick() {{ wait 1s }}
    on fired {{ heard += 1 }}
    predicted on press(@game:grapple) {{
        casts += 1
        server {{
            emit fired
            start tick()
            entity.play_sound(chime)
        }}
    }}
    predicted on release(@game:grapple, held: time) {{
        if held > 1s {{ casts += 10 }}
        server {{ if world.players.count > 0 {{ entity.despawn() }} }}
    }}
}}
"
        ),
    )];
    let mods: [&[(&str, String)]; 3] = [&grapple, &staff, &others];
    let mut seen = std::collections::BTreeMap::new();
    let mut ran = 0;
    for files in mods {
        let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (*a, b.as_str())).collect();
        let linked = linked(build(&backend, &files));
        let decls = declared(&backend, &linked);
        for (entry, trigger) in entries(&linked) {
            for server in [false, true] {
                let mut h = Scripted::new();
                h.server = server;
                fresh(&mut h, &decls, PRESSER, !server);
                ref_of(&mut h);
                trace_hits(&mut h);
                h.on("manifold:entity/predicted#cooldown-ready-of", |_, _| {
                    Ok(vec![Val::I32(1)])
                });
                h.on("manifold:entity/predicted#start-cooldown-of", |_, _| {
                    Ok(vec![])
                });
                h.on("manifold:render/local-cues#play-sound", |_, _| {
                    Ok(vec![Val::I64(0)])
                });
                for import in [
                    "manifold:audio/sound-events#emit",
                    "manifold:entity/motion#start",
                    "manifold:entity/motion#start-until-released",
                    "manifold:entity/messages#raise",
                    "manifold:entity/entity#check-ops",
                    "manifold:entity/entity#submit",
                    "manifold:entity/entity#players-in",
                ] {
                    h.on(import, ok);
                }
                asset_keys(&mut h);
                h.on("manifold:entity/motion#stop", |_, _| Ok(vec![]));
                h.on("manifold:entity/brain#make-noise", |_, _| Ok(vec![]));
                h.on("manifold:core/tasks#start", |cx, args| {
                    let rp = args[2].i32() as u32;
                    cx.u8(rp, 0);
                    cx.u64(rp + 8, 31);
                    Ok(vec![])
                });
                let mut run = Run::new(&linked, h);
                run.predicted(&entry, PRESSER, trigger)
                    .unwrap_or_else(|e| panic!("{entry} (server {server}): {e:?}"));
                ran += 1;
                for a in &run.host().log {
                    let class = classes.of(&a.name);
                    let outside = a.depth == 0;
                    seen.entry((a.name.clone(), class.clone()))
                        .or_insert([false, false])[usize::from(!outside)] = true;
                    assert!(
                        !outside || class == "route" || class == "read",
                        "{entry} (server {server}) calls `{}` outside server {{ }}, which the engine classes `{class}` there",
                        a.name
                    );
                }
            }
        }
    }
    assert!(ran >= 12, "every entry ran on both machines: {ran}");
    // The table, for the report (`--nocapture`).
    for ((name, class), [outside, inside]) in &seen {
        eprintln!(
            "{class:7} {}{} {name}",
            if *outside { "outside " } else { "        " },
            if *inside { "inside" } else { "      " },
        );
    }
    // What is asked for only inside a block really is the server's.
    let key = (
        "manifold:entity/entity#ref-of".to_string(),
        "server".to_string(),
    );
    assert_eq!(seen.get(&key), Some(&[false, true]));
}

/// P3, the compiler's side: inside `server { }` the frost staff reaches the entity
/// it hit through the call's bundle, as an ordinary server handler does. The
/// engine answers such a read from the live world only inside a block (its
/// P3-A change); outside one, and on the player's machine, another entity's parts
/// are absent, and the generated code must not ask for them there.
///
/// This is the staff's block run against a scripted host, not against the engine:
/// that a cast slows someone in the game is still to be seen by a two-machine
/// end-to-end test.
#[test]
fn p3_a_server_block_reaches_the_entity_it_hit_through_the_bundle() {
    let Some(backend) = backend() else { return };
    let linked = staff_mod(&backend);
    let decls = declared(&backend, &linked);
    const TARGET: (u64, u64) = (99, 990);
    let applied = |n: i64| Bytes::default().int(n).done();
    let host = |server: bool| {
        let mut h = staff_host(server);
        h.presser = Some(PRESSER);
        fresh(&mut h, &decls, PRESSER, !server);
        h.parts.insert((TARGET.0, part("effects")), vec![]);
        h.parts
            .insert((TARGET.0, part("effects--public")), applied(0));
        // The trace meets the target.
        h.on("manifold:entity/entity#trace", |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let mut hits = vec![1u8];
            for x in [1.0f64, 2.0, 3.0] {
                hits.extend_from_slice(&x.to_le_bytes());
            }
            for x in [0.0f32, 1.0, 0.0, 5.0] {
                hits.extend_from_slice(&x.to_le_bytes());
            }
            hits.push(0);
            hits.push(1);
            varint(TARGET.0, &mut hits);
            varint(TARGET.1, &mut hits);
            hits.push(0);
            cx.u8(rp, 0);
            cx.list_at(rp + 4, 1, 4, &hits);
            Ok(vec![])
        });
        h.on("manifold:entity/predicted#start-cooldown-of", |_, _| {
            Ok(vec![])
        });
        h.on("manifold:render/local-cues#play-sound", |_, _| {
            Ok(vec![Val::I64(0)])
        });
        h
    };
    const READ: &str =
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-entity-component";

    // The server: the target's Effects and the holder's are both applied to.
    let mut run = Run::new(&linked, host(true));
    run.predicted("FrostStaff.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    assert_eq!(
        run.host().parts[&(TARGET.0, part("effects--public"))],
        applied(1),
        "the target is slowed"
    );
    assert_eq!(
        run.host().parts[&(PRESSER, part("effects--public"))],
        applied(1),
        "the holder is hastened"
    );
    let of_target: Vec<u32> = run
        .host()
        .asked(READ)
        .iter()
        .filter(|a| a.args[1] == Val::I64(TARGET.0 as i64))
        .map(|a| a.depth)
        .collect();
    assert!(!of_target.is_empty());
    assert!(
        of_target.iter().all(|d| *d >= 1),
        "the target is read only inside the block: {of_target:?}"
    );

    // The player's machine: the block is skipped, and the target is never asked for.
    let mut run = Run::new(&linked, host(false));
    run.predicted("FrostStaff.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    assert!(
        run.host()
            .asked(READ)
            .iter()
            .all(|a| a.args[1] == Val::I64(PRESSER as i64))
    );
    assert_eq!(
        run.host().parts[&(TARGET.0, part("effects--public"))],
        applied(0)
    );
}

/// The host's rule for a cooldown key a mod names (the engine's
/// `manifold_mod_types::script::scoped_cooldown_key`): a key already in the mod's
/// own names is that key, any other gets the mod's id before it.
fn host_scoped(mod_id: &str, key: &str) -> String {
    match key.strip_prefix(mod_id) {
        Some(rest) if rest.starts_with(':') => key.to_string(),
        _ => format!("{mod_id}:{key}"),
    }
}

/// Second engine wave: the host keeps every cooldown key under the calling mod's
/// id, so the compiled code hands over the key as the script wrote it (it used to
/// put `<mod>:` before it itself), and the effect record carries the string the
/// host ends up with. `"game:recharge"` and `"recharge"` are one cooldown.
#[test]
fn a_cooldown_key_goes_to_the_host_as_written_and_its_record_is_the_hosts_key() {
    let Some(backend) = backend() else { return };
    let src = "component Quick {
    sync var casts = 0
    let length = 1s
    predicted on press(@game:cast) {
        casts += 1
        entity.start_cooldown(\"recharge\", for: length)
        entity.start_cooldown(\"game:recharge\", for: length)
        entity.start_cooldown(\"other:recharge\", for: length)
        entity.start_cooldown(\"gamer:recharge\", for: length)
    }
}
";
    let linked = linked(build(&backend, &[("quick.pta", src)]));
    let got: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
    let into = std::rc::Rc::clone(&got);
    let mut h = Scripted::new();
    h.server = false;
    h.parts.insert(
        (PRESSER, part("quick--public")),
        Bytes::default().int(0).done(),
    );
    h.parts.insert(
        (PRESSER, part("quick--settings")),
        Bytes::default().float(1.0).done(),
    );
    h.on(
        "manifold:entity/predicted#start-cooldown-of",
        move |cx, args| {
            into.borrow_mut().push(cx.text(args[1], args[2]));
            Ok(vec![])
        },
    );
    let mut run = Run::new(&linked, h);
    run.predicted("Quick.press@game:cast", PRESSER, Trigger::Press)
        .unwrap();
    let written = [
        "recharge",
        "game:recharge",
        "other:recharge",
        "gamer:recharge",
    ];
    assert_eq!(*got.borrow(), written, "the keys as the script wrote them");
    let effects = patina_manifold::effect_records::decode(&linked.pir.host_records).unwrap();
    let mut records: Vec<(u32, &str)> = effects
        .iter()
        .filter(|e| e.kind == 1)
        .map(|e| (e.pos.line, e.key.as_str()))
        .collect();
    records.sort();
    let records: Vec<&str> = records.into_iter().map(|(_, k)| k).collect();
    let hosts: Vec<String> = written.iter().map(|k| host_scoped(MOD, k)).collect();
    assert_eq!(records, hosts);
    assert_eq!(
        records,
        [
            "game:recharge",
            "game:recharge",
            "game:other:recharge",
            "game:gamer:recharge"
        ]
    );
}

// ---- asset settings in predicted code (second engine wave) -------------------------

/// The real backend, with the host's table saying of asset kind `kind` that the
/// player's machine knows it (`Some(true)`), that only the server does
/// (`Some(false)`), or with no table at all (`None`, an engine from before it).
/// The glue goes by the table, never by a kind's name, so a kind the prelude has
/// (`sound`) stands for the ones it has not yet (a loot table, a team kind).
fn backend_saying(
    kind: &str,
    predicted: Option<bool>,
) -> Option<std::sync::Arc<patina_manifold::Backend>> {
    let engine = engine()?;
    let mut bundle = patina_host::HostBundle::read_manifold_checkout(&engine).unwrap();
    match predicted {
        Some(on) => {
            let table = bundle
                .description
                .assets_predicted
                .as_mut()
                .expect("the table");
            table.insert(kind.to_string(), on);
        }
        None => bundle.description.assets_predicted = None,
    }
    Some(std::sync::Arc::new(
        patina_manifold::Backend::new(bundle).expect("the backend"),
    ))
}

const TUNED: &str = "component Tuned {
    let thud = @base:frost_cast
    sync var casts = 0
    var heard = 0

    predicted on press(@game:cast) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        casts += 1
        play_cue(thud, at: hit.point)
        server {
            heard += 1
            play_cue(thud, at: hit.point)
        }
    }
}
";

/// The same handler with its only read of the setting inside the block.
const TUNED_IN_BLOCK: &str = "component Tuned {
    let thud = @base:frost_cast
    sync var casts = 0
    var heard = 0

    predicted on press(@game:cast) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        casts += 1
        server {
            heard += 1
            play_cue(thud, at: hit.point)
        }
    }
}
";

const LOCAL_CUE: &str = "manifold:render/local-cues#play-sound";
const SOUND_EVENT: &str = "manifold:audio/sound-events#emit";
const ASSET_KEY: &str = "manifold:entity/entity#asset-key";

type Heard = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

/// A host for [`TUNED`] on body [`PRESSER`], its `thud` tuned to dense id 9, which
/// the host's registry names `base:hook_thunk`. Returns the keys of the cues the
/// machine played itself and of the sound events it sent.
fn tuned_host(server: bool) -> (Scripted, Heard, Heard) {
    let mut h = Scripted::new();
    h.server = server;
    h.parts
        .insert((PRESSER, part("tuned")), Bytes::default().int(0).done());
    h.parts.insert(
        (PRESSER, part("tuned--public")),
        Bytes::default().int(0).done(),
    );
    h.parts.insert(
        (PRESSER, part("tuned--settings")),
        Bytes::default().uint(9).done(),
    );
    trace_hits(&mut h);
    ref_of(&mut h);
    h.on(ASSET_KEY, |cx, args| {
        assert_eq!(args[2], Val::I32(9), "the setting's dense id");
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, b"base:hook_thunk");
        Ok(vec![])
    });
    let (local, events): (Heard, Heard) = Default::default();
    let into = std::rc::Rc::clone(&local);
    h.on(LOCAL_CUE, move |cx, args| {
        into.borrow_mut().push(cx.text(args[0], args[1]));
        Ok(vec![Val::I64(0)])
    });
    let into = std::rc::Rc::clone(&events);
    h.on(SOUND_EVENT, move |cx, args| {
        into.borrow_mut().push(cx.text(args[0], args[1]));
        ok(cx, args)
    });
    (h, local, events)
}

/// A setting that names an asset the player's machine knows reads as tuned in a
/// predicted handler, on both machines, outside `server { }` and inside it: the
/// engine answers `asset-key` alike on both (it used to answer only on the server,
/// so the setting read as its declared default).
#[test]
fn a_tuned_asset_setting_is_resolved_on_both_machines() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tuned.pta", TUNED)]));
    for server in [false, true] {
        let (h, local, events) = tuned_host(server);
        let mut run = Run::new(&linked, h);
        run.predicted("Tuned.press@game:cast", PRESSER, Trigger::Press)
            .unwrap_or_else(|e| panic!("server {server}: {e:?}"));
        let asked = run.host().asked(ASSET_KEY);
        assert_eq!(
            asked.len(),
            1,
            "server {server}: once, when the frames open"
        );
        assert_eq!(asked[0].depth, 0, "outside any block");
        assert_eq!(*local.borrow(), ["base:hook_thunk"], "server {server}");
        let sent: &[&str] = if server { &["base:hook_thunk"] } else { &[] };
        assert_eq!(*events.borrow(), sent, "server {server}");
    }
}

/// An asset kind only the server knows (a loot table, a team kind, an amount; here
/// the host's table says so of sounds): `asset-key` outside a block would fail the
/// run on both machines, so the frames' decode does not ask. The server asks when
/// the block opens, so the block reads the setting as tuned.
#[test]
fn a_server_only_asset_setting_is_resolved_when_a_block_opens() {
    for table in [Some(false), None] {
        let Some(backend) = backend_saying("sound", table) else {
            return;
        };
        let linked = linked(build(&backend, &[("tuned.pta", TUNED_IN_BLOCK)]));

        // The player's machine never asks.
        let (h, local, events) = tuned_host(false);
        let mut run = Run::new(&linked, h);
        run.predicted("Tuned.press@game:cast", PRESSER, Trigger::Press)
            .unwrap();
        assert!(run.host().asked(ASSET_KEY).is_empty(), "{table:?}");
        assert!(local.borrow().is_empty() && events.borrow().is_empty());

        // The server asks inside the block, and nowhere else.
        let (h, _, events) = tuned_host(true);
        let mut run = Run::new(&linked, h);
        run.predicted("Tuned.press@game:cast", PRESSER, Trigger::Press)
            .unwrap();
        let asked = run.host().asked(ASSET_KEY);
        assert_eq!(asked.len(), 1, "{table:?}: once, when the block opens");
        assert_eq!(asked[0].depth, 1, "{table:?}: inside the block");
        assert_eq!(*events.borrow(), ["base:hook_thunk"], "{table:?}");
        // The block's own change is kept through the reload.
        assert_eq!(
            run.host().parts[&(PRESSER, part("tuned"))],
            Bytes::default().int(1).done()
        );
    }
}

/// Reading such a setting outside a block is refused at the build (`P0846`), at
/// the read, and so is calling a function that reads it. With no table the host
/// says nothing of kinds, and the build says nothing either.
#[test]
fn reading_a_server_only_asset_setting_outside_a_block_is_refused() {
    let Some(backend) = backend_saying("sound", Some(false)) else {
        return;
    };
    let b = build(&backend, &[("tuned.pta", TUNED)]);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    let d = errors[0];
    assert_eq!(d.code, "P0846");
    assert!(d.message.contains("`thud`"), "{}", d.message);
    assert!(d.message.contains("a sound"), "{}", d.message);
    let at = TUNED.find("play_cue(thud").unwrap() + "play_cue(".len();
    assert_eq!(
        d.range.start as usize, at,
        "at the read, the one outside the block"
    );

    // Inside the block alone it builds.
    linked(build(&backend, &[("tuned.pta", TUNED_IN_BLOCK)]));

    // A function that reads it, called outside a block, is refused at the call.
    let through = TUNED.replace(
        "    predicted on press",
        "    fn ring(at: Vec3) { play_cue(thud, at: at) }\n\n    predicted on press",
    );
    let through = through.replacen("play_cue(thud, at: hit.point)", "ring(hit.point)", 1);
    let b = build(&backend, &[("tuned.pta", &through)]);
    let codes: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, ["P0841"], "{:#?}", b.diagnostics);

    // No table: no rule.
    let Some(backend) = backend_saying("sound", None) else {
        return;
    };
    linked(build(&backend, &[("tuned.pta", TUNED)]));
}

/// An `asset-key` the engine cannot answer fails the run with its reason. It used
/// to leave the setting at its declared default and say nothing (the engine wanted
/// entity access for it, which not every call declares; it no longer does).
#[test]
fn an_asset_key_the_engine_refuses_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tuned.pta", TUNED)]));
    let (mut h, _, _) = tuned_host(true);
    // An error, whichever case is first.
    h.on(ASSET_KEY, |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u64(rp, 0);
        cx.u64(rp + 8, 0);
        cx.u8(rp, 1);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let out = run.predicted("Tuned.press@game:cast", PRESSER, Trigger::Press);
    assert!(
        matches!(out, Err(patina_interp::Trap::Unreachable { .. })),
        "{out:?}"
    );
    let why = run
        .host()
        .failing
        .last()
        .expect("a reason was given")
        .clone();
    assert!(why.contains("asset"), "{why}");
}
