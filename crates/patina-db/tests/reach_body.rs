//! Tier 1: moving a player's body, and the speeds it walks at, from server code
//! (`manifold:entity/player-body`, feature `player_body`).
//!
//! - `player.teleport(to:, yaw:, pitch:)` gives `to` as the body's feet; the engine
//!   takes its eye. The first move asks for the feet plus a standing eye (1.62 m up),
//!   the feet it landed at are read back, and when the body's eye is elsewhere a
//!   second move asks for the feet plus the eye the first measured, so the feet stand
//!   where code asked. The place given back is the feet, wherever the engine stood
//!   them (a body that doesn't fit stands nearby);
//! - without `yaw` and `pitch` the body's own look is kept (its row's); with them,
//!   the engine's radians;
//! - the engine's `unknown-peer`, `no-body`, `not-loaded` and `no-room` are
//!   `TeleportError`'s `away`, `no_body`, `unloaded` and `no_room`, through `try` and
//!   `match`; `invalid` and `not-permitted` fail the run in the engine's words;
//! - a mod whose `mod.toml` doesn't list `entity.teleport` is refused at the build
//!   (P0445); client code is refused it, and it is a change: not in a read-only
//!   context, and the server's in predicted code;
//! - `walk_speed`, `sprint_speed`, `sneak_speed` are the engine's `body-speeds`, none
//!   when it gives none, and reads;
//! - an engine without `player_body` builds no mod that uses any of them.
//!
//! Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use patina_wasm::abi::Types;
use review_backend_support::*;

const TELEPORT: &str = "manifold:entity/player-body#teleport-player";
const SPEEDS: &str = "manifold:entity/player-body#body-speeds";
const ROWS: &str = "manifold:entity/entity#read-entities";

/// The gate's entity and the user's body: player 9's.
const GATE: (u64, u64) = (2, 20);
const BODY: (u64, u64) = (4, 40);

/// Where code asks the feet to stand: `5.5m * .east + 64m * .up + 2.5m * .north`.
const TO: [f64; 3] = [5.5, 64.0, -2.5];

/// The body as the scripted engine keeps it: its feet and look, the eye its model
/// gives (above the feet), how the engine answers the next moves, and the moves
/// asked (eye, yaw, pitch).
struct Body {
    feet: [f64; 3],
    yaw: f32,
    pitch: f32,
    eye: [f64; 3],
    /// Each move's answer in turn: none stands the body where asked; a shift stands
    /// it that far off (a search); a refusal is the error's case and its words.
    answers: Vec<Answer>,
    asked: Vec<([f64; 3], f32, f32)>,
}

#[derive(Clone, Debug)]
enum Answer {
    Stand([f64; 3]),
    Refuse(&'static str, Option<&'static str>),
}

type Shared = Rc<RefCell<Body>>;

fn body(eye: [f64; 3]) -> Shared {
    Rc::new(RefCell::new(Body {
        feet: [0.0, 70.0, 0.0],
        yaw: 0.75,
        pitch: -0.25,
        eye,
        answers: Vec::new(),
        asked: Vec::new(),
    }))
}

/// The body's row (`entity-rows`): one row, one world, its pose.
fn rows(b: &Body) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(1u32.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend([0u8; 16]);
    out.extend(BODY.0.to_le_bytes());
    out.extend(BODY.1.to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    for x in b.feet {
        out.extend(x.to_le_bytes());
    }
    out.extend(b.yaw.to_le_bytes());
    out.extend(b.pitch.to_le_bytes());
    out
}

/// A server's host where player 9's body is `body`, answering its moves as the
/// engine does and its speeds as `speeds` says.
fn host(
    backend: &Backend,
    linked: &patina_manifold::Linked,
    local: &str,
    body: &Shared,
    speeds: Option<[f32; 3]>,
) -> Scripted {
    let decls = declared(backend, linked);
    let mut h = Scripted::new();
    h.parts
        .insert((GATE.0, part(local)), default_of(&decls, local));
    players_mocks(&mut h, backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some(BODY),
        }]
    });
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let entity = format!("manifold:entity/entity@{v}");
    let (rpo, _, _) = t
        .result_payload(&t.result_of(&entity, "read-entities").unwrap())
        .unwrap();
    let at = Rc::clone(body);
    h.on(ROWS, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let handle = u64::from_le_bytes(cx.bytes(args[0], Val::I32(8)).try_into().unwrap());
        let bytes = if handle == BODY.0 {
            rows(&at.borrow())
        } else {
            let mut none = Vec::new();
            none.extend(0u32.to_le_bytes());
            none.extend(0u32.to_le_bytes());
            none
        };
        cx.list_at(rp, 0, rpo, &bytes);
        Ok(vec![])
    });
    let iface = format!("manifold:entity/player-body@{v}");
    let ret = t.result_of(&iface, "teleport-player").unwrap();
    let (po, pose, err) = t.result_payload(&ret).unwrap();
    let (pose, err) = (pose.unwrap(), err.unwrap());
    let (eye_at, eye) = t.field(&pose, "eye").unwrap();
    let axes: Vec<u32> = ["x", "y", "z"]
        .iter()
        .map(|n| po + eye_at + t.field(&eye, n).unwrap().0)
        .collect();
    let yaw_at = po + t.field(&pose, "yaw").unwrap().0;
    let pitch_at = po + t.field(&pose, "pitch").unwrap().0;
    let words_at = po + t.variant_payload(&err).unwrap();
    let cases: Vec<(String, u32)> = [
        "unknown-peer",
        "no-body",
        "not-permitted",
        "invalid",
        "not-loaded",
        "no-room",
    ]
    .iter()
    .map(|c| (c.to_string(), t.case(&err, c).unwrap()))
    .collect();
    let moved = Rc::clone(body);
    h.on(TELEPORT, move |cx, args| {
        assert_eq!(args[0].i64(), 9, "the player's connection");
        let f = |v: &Val| match v {
            Val::F64(x) => *x,
            other => panic!("an f64, found {other:?}"),
        };
        let g = |v: &Val| match v {
            Val::F32(x) => *x,
            other => panic!("an f32, found {other:?}"),
        };
        let eye_to = [f(&args[1]), f(&args[2]), f(&args[3])];
        let (yaw, pitch) = (g(&args[4]), g(&args[5]));
        let rp = args[args.len() - 1].i32() as u32;
        let mut b = moved.borrow_mut();
        b.asked.push((eye_to, yaw, pitch));
        let answer = if b.answers.is_empty() {
            Answer::Stand([0.0; 3])
        } else {
            b.answers.remove(0)
        };
        match answer {
            Answer::Stand(shift) => {
                let eye = b.eye;
                b.feet = [0, 1, 2].map(|k| eye_to[k] - eye[k] + shift[k]);
                b.yaw = yaw;
                b.pitch = pitch.clamp(-1.5, 1.5);
                cx.u8(rp, 0);
                for k in 0..3 {
                    cx.u64(rp + axes[k], (b.feet[k] + eye[k]).to_bits());
                }
                cx.u32(rp + yaw_at, b.yaw.to_bits());
                cx.u32(rp + pitch_at, b.pitch.to_bits());
            }
            Answer::Refuse(case, words) => {
                let k = cases.iter().find(|(c, _)| c == case).unwrap().1;
                cx.u8(rp, 1);
                cx.u8(rp + po, k as u8);
                if let Some(w) = words {
                    let p = cx.alloc(w.as_bytes());
                    cx.u32(rp + words_at, p);
                    cx.u32(rp + words_at + 4, w.len() as u32);
                }
            }
        }
        Ok(vec![])
    });
    let sret = t.result_of(&iface, "body-speeds").unwrap();
    let (spo, rec) = t.option_payload(&sret).unwrap();
    let at: Vec<u32> = ["walk", "sprint", "sneak"]
        .iter()
        .map(|n| spo + t.field(&rec, n).unwrap().0)
        .collect();
    h.on(SPEEDS, move |cx, args| {
        assert_eq!(args[0].i64(), 9, "the player's connection");
        let rp = args[args.len() - 1].i32() as u32;
        match speeds {
            None => cx.u8(rp, 0),
            Some(s) => {
                cx.u8(rp, 1);
                for k in 0..3 {
                    cx.u32(rp + at[k], s[k].to_bits());
                }
            }
        }
        Ok(vec![])
    });
    h
}

/// The gate's vars as its part keeps them: `k` (an int) and then `x`, `y`, `z`.
fn vars(run: &mut Run<'_>, local: &str) -> (i64, [f64; 3]) {
    let bytes = run.host().parts[&(GATE.0, part(local))].clone();
    let mut v = 0u64;
    let mut shift = 0;
    let mut n = 0;
    for b in &bytes {
        n += 1;
        v |= u64::from(b & 0x7f) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            break;
        }
    }
    let k = ((v >> 1) as i64) ^ -((v & 1) as i64);
    let rest = &bytes[n..];
    assert_eq!(rest.len(), 24, "three f64s after `k`: {bytes:?}");
    let f = |i: usize| f64::from_le_bytes(rest[8 * i..8 * i + 8].try_into().unwrap());
    (k, [f(0), f(1), f(2)])
}

const GATE_SRC: &str = "component Gate {
    var k = 0
    var x = 0m
    var y = 0m
    var z = 0m

    fn go(p: Player) -> Vec3 fails TeleportError {
        return try p.teleport(to: 5.5m * .east + 64m * .up + 2.5m * .north)
    }

    on use(user: Player) {
        match go(user) {
            at: Vec3 => {
                k = 10
                x = at.x
                y = at.y
                z = at.z
            }
            .away => { k = 1 }
            .no_body => { k = 2 }
            .unloaded => { k = 3 }
            .no_room => { k = 4 }
        }
    }
}
";

const TURN_SRC: &str = "component Turn {
    var k = 0
    var x = 0m
    var y = 0m
    var z = 0m

    on use(user: Player) {
        let at = user.teleport(to: 5.5m * .east + 64m * .up + 2.5m * .north, yaw: 90deg, pitch: -30deg) ?? return
        k = 10
        x = at.x
        y = at.y
        z = at.z
    }
}
";

fn gate(backend: &std::sync::Arc<Backend>, src: &str) -> patina_manifold::Linked {
    linked(build(backend, &[("gate.pta", src)]))
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9)
}

/// A body whose eye stands 1.62 m above its feet moves once: the engine is asked
/// for the eye 1.62 m above `to`, keeps the body's own look, and the feet given
/// back are where it stood them, `to`.
#[test]
fn feet_become_the_eye_in_one_move() {
    let Some(backend) = backend() else { return };
    let linked = gate(&backend, GATE_SRC);
    let b = body([0.0, 1.62, 0.0]);
    let mut run = Run::new(&linked, host(&backend, &linked, "gate", &b, None));
    run.dispatch("Gate", "use", GATE, BODY).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    let asked = b.borrow().asked.clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(near(asked[0].0, [5.5, 65.62, -2.5]), "{asked:?}");
    assert_eq!(
        (asked[0].1, asked[0].2),
        (0.75, -0.25),
        "the body's own look"
    );
    let (k, at) = vars(&mut run, "gate");
    assert_eq!(k, 10);
    assert!(near(at, TO), "{at:?}");
    assert!(near(b.borrow().feet, TO), "{:?}", b.borrow().feet);
}

/// A body whose eye is elsewhere (a crouch, a model's eyes socket forward of the
/// feet) moves twice: the second move asks for the feet plus the eye the first
/// measured, and stands the feet at `to`. A body that doesn't fit there stands
/// where the engine finds room, and that is the place given back.
#[test]
fn another_eye_is_measured_and_the_feet_stand_where_asked() {
    let Some(backend) = backend() else { return };
    let linked = gate(&backend, GATE_SRC);
    let eye = [0.1, 1.27, -0.05];
    let b = body(eye);
    let mut run = Run::new(&linked, host(&backend, &linked, "gate", &b, None));
    run.dispatch("Gate", "use", GATE, BODY).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    let asked = b.borrow().asked.clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(near(asked[0].0, [5.5, 65.62, -2.5]), "{asked:?}");
    assert!(near(asked[1].0, [5.6, 65.27, -2.55]), "{asked:?}");
    assert_eq!(
        (asked[1].1, asked[1].2),
        (0.75, -0.25),
        "the same look twice"
    );
    let (k, at) = vars(&mut run, "gate");
    assert_eq!(k, 10);
    assert!(near(at, TO), "{at:?}");
    assert!(near(b.borrow().feet, TO));

    // No room at `to`: the engine stands it a block up, both times.
    let b = body(eye);
    b.borrow_mut().answers = vec![
        Answer::Stand([0.0, 1.0, 0.0]),
        Answer::Stand([0.0, 1.0, 0.0]),
    ];
    let mut run = Run::new(&linked, host(&backend, &linked, "gate", &b, None));
    run.dispatch("Gate", "use", GATE, BODY).unwrap();
    let (k, at) = vars(&mut run, "gate");
    assert_eq!(k, 10);
    assert!(near(at, [5.5, 65.0, -2.5]), "{at:?}");

    // The second move refused: the body stands where the first put it, and that is
    // where its feet are said to be.
    let b = body(eye);
    b.borrow_mut().answers = vec![Answer::Stand([0.0; 3]), Answer::Refuse("no-room", None)];
    let mut run = Run::new(&linked, host(&backend, &linked, "gate", &b, None));
    run.dispatch("Gate", "use", GATE, BODY).unwrap();
    let (k, at) = vars(&mut run, "gate");
    assert_eq!(k, 10);
    let first = [5.5 - 0.1, 64.0 + 1.62 - 1.27, -2.5 + 0.05];
    assert!(near(at, first), "{at:?}");
    assert!(near(b.borrow().feet, first));
}

/// `yaw:` and `pitch:` are the engine's radians: 90deg is a quarter turn left.
#[test]
fn a_look_given_is_passed_as_radians() {
    let Some(backend) = backend() else { return };
    let linked = gate(&backend, TURN_SRC);
    let b = body([0.0, 1.62, 0.0]);
    let mut run = Run::new(&linked, host(&backend, &linked, "turn", &b, None));
    run.dispatch("Turn", "use", GATE, BODY).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    let asked = b.borrow().asked.clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].1, std::f64::consts::FRAC_PI_2 as f32);
    assert_eq!(asked[0].2, (-std::f64::consts::FRAC_PI_6) as f32);
    let (k, at) = vars(&mut run, "turn");
    assert_eq!(k, 10);
    assert!(near(at, TO));
}

/// Each of the engine's answers code is given is a `TeleportError` case through
/// `try` and `match`, and nothing moved; a value that isn't finite and a node the
/// server denies fail the run in the engine's words.
#[test]
fn each_refusal_is_a_case_or_a_failed_run() {
    let Some(backend) = backend() else { return };
    let linked = gate(&backend, GATE_SRC);
    for (case, k) in [
        ("unknown-peer", 1),
        ("no-body", 2),
        ("not-loaded", 3),
        ("no-room", 4),
    ] {
        let b = body([0.0, 1.62, 0.0]);
        b.borrow_mut().answers = vec![Answer::Refuse(case, None)];
        let mut run = Run::new(&linked, host(&backend, &linked, "gate", &b, None));
        run.dispatch("Gate", "use", GATE, BODY).unwrap();
        assert!(
            run.host().failing.is_empty(),
            "{case}: {:?}",
            run.host().failing
        );
        assert_eq!(vars(&mut run, "gate").0, k, "{case}");
        assert_eq!(b.borrow().asked.len(), 1, "{case}: asked once");
        assert_eq!(b.borrow().feet, [0.0, 70.0, 0.0], "{case}: nothing moved");
    }
    for (case, words, said) in [
        (
            "invalid",
            "the pose is not finite",
            "the pose is not finite",
        ),
        (
            "not-permitted",
            "entity.teleport",
            "the server doesn't let this mod move players, the node it names: entity.teleport",
        ),
    ] {
        let b = body([0.0, 1.62, 0.0]);
        b.borrow_mut().answers = vec![Answer::Refuse(case, Some(words))];
        let mut run = Run::new(&linked, host(&backend, &linked, "gate", &b, None));
        let out = run.dispatch("Gate", "use", GATE, BODY);
        assert!(out.is_err(), "{case}: the run fails, but {out:?}");
        let why = run.host().failing.last().cloned().unwrap_or_default();
        assert!(why.contains("the player wasn't moved"), "{case}: {why}");
        assert!(why.contains(said), "{case}: {why}");
    }
}

const PACE_SRC: &str = "component Pace {
    var k = 0
    var x = 0m/s
    var y = 0m/s
    var z = 0m/s

    on use(user: Player) {
        if let w = user.walk_speed {
            x = w
        } else {
            k = 1
        }
        y = user.sprint_speed ?? 0m/s
        z = user.sneak_speed ?? 0m/s
    }
}
";

/// The three speeds, each the engine's `f32` in metres a second; none when the
/// engine gives none.
#[test]
fn the_speeds_are_the_engines() {
    let Some(backend) = backend() else { return };
    let linked = gate(&backend, PACE_SRC);
    let b = body([0.0, 1.62, 0.0]);
    let mut run = Run::new(
        &linked,
        host(&backend, &linked, "pace", &b, Some([4.25, 5.5, 1.25])),
    );
    run.dispatch("Pace", "use", GATE, BODY).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    assert_eq!(vars(&mut run, "pace"), (0, [4.25, 5.5, 1.25]));
    let mut run = Run::new(&linked, host(&backend, &linked, "pace", &b, None));
    run.dispatch("Pace", "use", GATE, BODY).unwrap();
    assert_eq!(vars(&mut run, "pace"), (1, [0.0, 0.0, 0.0]));
    assert_eq!(run.host().asked(SPEEDS).len(), 3);
}

/// What each binding may be called from: `teleport` changes the world (no read-only
/// context, the server's in predicted code, not client code's); the speeds read.
#[test]
fn a_move_is_a_change_and_the_speeds_are_reads() {
    let Some(backend) = backend() else { return };
    let r = &backend.resolved;
    let id = |target: &str| {
        backend
            .prelude
            .all_members()
            .find(|m| m.target.as_deref() == Some(target))
            .unwrap_or_else(|| panic!("{target}"))
            .id
    };
    let tp = id("guest:player.teleport");
    assert_eq!(r.reads[&tp], false);
    assert_eq!(r.client[&tp], false);
    assert_eq!(r.predicted[&tp], patina_sema::prelude::Predicted::Server);
    for s in ["walk", "sprint", "sneak"] {
        let b = id(&format!("guest:player.{s}_speed"));
        assert_eq!(r.reads[&b], true, "{s}");
        assert_eq!(r.client[&b], false, "{s}");
    }
    // Client code is refused it.
    let src = "client component Hop {\n    on frame(dt: time) {\n        let at = me.teleport(to: entity.position) ?? return\n    }\n}\n";
    let b = build(&backend, &[("hop.pta", src)]);
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0854", "{msg}");
}

/// A mod whose `mod.toml` doesn't ask for `entity.teleport` is refused at the build.
#[test]
fn a_move_needs_entity_teleport_in_the_mods_uses() {
    let Some(backend) = backend() else { return };
    let built = |manifest: &str| {
        let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
        db.set_assets(assets());
        db.set_uses(patina_manifold::package::uses_of_mod_toml(manifest));
        db.set_manifest(Some(manifest.to_string()));
        db.set_file("scripts/gate.pta", GATE_SRC.to_string());
        db.build("game", &Default::default())
    };
    let without = built("[package]\nid = \"game\"\n\n[permissions]\nuses = []\n");
    let errors: Vec<_> = without
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].0, "P0445", "{errors:?}");
    assert!(errors[0].1.contains("`entity.teleport`"), "{errors:?}");
    let with = built("[package]\nid = \"game\"\n\n[permissions]\nuses = [\"entity.teleport\"]\n");
    assert!(
        with.diagnostics.iter().all(|d| !d.is_error()),
        "{:?}",
        with.diagnostics
    );
}

/// An engine without `player_body` (and its two members): a mod that moves a
/// player or reads a speed isn't built, and says why; one that does neither builds.
#[test]
fn an_engine_without_the_body_builds_no_mod_that_moves_one() {
    let Some(engine) = engine() else { return };
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle
        .description
        .features
        .insert("player_body".into(), false);
    let player = bundle
        .description
        .kinds
        .get_mut("Player")
        .expect("the host's Player");
    for m in ["teleport", "body_speeds"] {
        assert!(
            player.members.remove(m).is_some(),
            "this engine has `Player.{m}`"
        );
    }
    let backend = std::sync::Arc::new(Backend::new(bundle).expect("a backend"));
    let want = "this engine gives a mod no way to move a player's body (`player_body`): `player.teleport`, `walk_speed`, `sprint_speed` and `sneak_speed` aren't built against it";
    for src in [GATE_SRC, PACE_SRC] {
        let said: Vec<String> = build(&backend, &[("gate.pta", src)])
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.message.clone())
            .collect();
        assert_eq!(said.len(), 1, "{said:#?}");
        assert!(said[0].contains(want), "{said:#?}");
    }
    let plain =
        "component Hello {\n    on use(user: Player) {\n        user.tell(\"hi\")\n    }\n}\n";
    linked(build(&backend, &[("hello.pta", plain)]));
}
