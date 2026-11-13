//! Predicted entries, run (review findings P1, P2, P4, P9, P10, P11 and the frost
//! failure of 2026-11-13): the linked module's predicted entry is called as the
//! engine calls it, on the player's machine and on the server, against a scripted
//! host that writes down every import. Skipped when no engine is linked.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn cooldown() -> String {
    read("tests/mods/patina-frost/scripts/cooldown.pta")
}

fn effects() -> String {
    read("tests/mods/patina-frost/scripts/effects.pta")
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
    h
}

/// The frost failure: decoding the staff's frames must not ask the server-only
/// `entity.asset-key` in a predicted run outside `server { }`, on either machine;
/// the settings keep their declared defaults there.
#[test]
fn a_predicted_entry_asks_no_asset_key_outside_a_server_block() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[
            ("frost_staff.pta", &staff()),
            ("cooldown.pta", &cooldown()),
            ("effects.pta", &effects()),
        ],
    ));
    for server in [false, true] {
        let mut run = Run::new(&linked, staff_host(server));
        run.predicted("FrostStaff.press@game:cast", PRESSER, Trigger::Press)
            .unwrap_or_else(|e| panic!("server {server}: {e:?}"));
        let asked = run.host().asked("manifold:entity/entity#asset-key").len();
        assert_eq!(asked, 0, "server {server}: asset-key was asked {asked} times");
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
    h.parts
        .insert((4, part("chime--settings")), Bytes::default().uint(9).done());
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
    assert_eq!(run.host().asked("manifold:entity/entity#asset-key").len(), 1);
    assert_eq!(*played.borrow(), "base:tuned_chime");
}
