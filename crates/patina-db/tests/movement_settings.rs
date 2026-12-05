//! P4's second lever, movement settings: `entity.movement.gravity`, a player's body's
//! gravity as a multiple of its world's (`manifold:entity/motion`, feature
//! `movement_gravity`).
//!
//! - setting it is the engine's `set-gravity-scale` of the body, the value as an
//!   `f32`; reading it is `gravity-scale`, none when the engine gives none;
//! - every refusal of a set fails the run in the engine's words (a body no player
//!   controls, a value outside 0 to 4, a mod the server doesn't let);
//! - it is server code's: a set is a change (no read-only context), refused in
//!   client code, and in predicted code it goes in `server { }`;
//! - a mod whose `mod.toml` doesn't list `entity.movement` is refused at the build
//!   (P0445);
//! - an engine without `movement_gravity` builds no mod that uses it.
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

const SET: &str = "manifold:entity/motion#set-gravity-scale";
const GET: &str = "manifold:entity/motion#gravity-scale";

/// The component's entity, the player's body (player 9's), which its player uses.
const BODY: (u64, u64) = (4, 40);

/// What the scripted engine keeps of the body: its scale (none: no player's body),
/// the scales asked to set, and how it answers a set (none: it accepts).
struct Engine {
    scale: Option<f32>,
    asked: Vec<(u64, f32)>,
    refuse: Option<(&'static str, Option<&'static str>)>,
}

type Shared = Rc<RefCell<Engine>>;

fn engine_of(scale: Option<f32>) -> Shared {
    Rc::new(RefCell::new(Engine {
        scale,
        asked: Vec::new(),
        refuse: None,
    }))
}

fn host(backend: &Backend, linked: &patina_manifold::Linked, local: &str, e: &Shared) -> Scripted {
    let decls = declared(backend, linked);
    let mut h = Scripted::new();
    h.parts
        .insert((BODY.0, part(local)), default_of(&decls, local));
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
    let iface = format!("manifold:entity/motion@{v}");
    let ret = t.result_of(&iface, "set-gravity-scale").unwrap();
    let (po, _, err) = t.result_payload(&ret).unwrap();
    let err = err.unwrap();
    let words_at = po + t.variant_payload(&err).unwrap();
    let cases: Vec<(String, u32)> = ["unknown-kind", "no-body", "too-large", "other"]
        .iter()
        .map(|c| (c.to_string(), t.case(&err, c).unwrap()))
        .collect();
    let at = Rc::clone(e);
    h.on(SET, move |cx, args| {
        let scale = match &args[1] {
            Val::F32(x) => *x,
            other => panic!("an f32, found {other:?}"),
        };
        let rp = args[args.len() - 1].i32() as u32;
        let mut e = at.borrow_mut();
        e.asked.push((args[0].i64() as u64, scale));
        match e.refuse {
            None => {
                e.scale = Some(scale);
                cx.u8(rp, 0);
            }
            Some((case, words)) => {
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
    let gret = t.result_of(&iface, "gravity-scale").unwrap();
    let (gpo, _) = t.option_payload(&gret).unwrap();
    let at = Rc::clone(e);
    h.on(GET, move |cx, args| {
        assert_eq!(args[0].i64() as u64, BODY.0, "the component's own body");
        let rp = args[args.len() - 1].i32() as u32;
        match at.borrow().scale {
            None => cx.u8(rp, 0),
            Some(s) => {
                cx.u8(rp, 1);
                cx.u32(rp + gpo, s.to_bits());
            }
        }
        Ok(vec![])
    });
    h
}

/// The component's two vars as its part keeps them: `k` (an int), then `g` (a
/// float).
fn vars(run: &mut Run<'_>, local: &str) -> (i64, f64) {
    let bytes = run.host().parts[&(BODY.0, part(local))].clone();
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
    assert_eq!(rest.len(), 8, "one f64 after `k`: {bytes:?}");
    (k, f64::from_le_bytes(rest.try_into().unwrap()))
}

const FLOAT_SRC: &str = "component Floaty {
    var k = 0
    var g = 0.0

    on use(user: Player) {
        entity.movement.gravity = 0.25
        k = 1
    }
}
";

const READ_SRC: &str = "component Scale {
    var k = 0
    var g = 0.0

    on use(user: Player) {
        if let s = entity.movement.gravity {
            g = s
        } else {
            k = 1
        }
    }
}
";

fn build_one(backend: &std::sync::Arc<Backend>, src: &str) -> patina_manifold::Linked {
    linked(build(backend, &[("mod.pta", src)]))
}

/// A set is the engine's `set-gravity-scale` of the component's own body, the value
/// an `f32`; the run goes on.
#[test]
fn a_set_is_the_engines_gravity_scale_of_the_body() {
    let Some(backend) = backend() else { return };
    let linked = build_one(&backend, FLOAT_SRC);
    let e = engine_of(Some(1.0));
    let mut run = Run::new(&linked, host(&backend, &linked, "floaty", &e));
    run.dispatch("Floaty", "use", BODY, BODY).unwrap();
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    assert_eq!(e.borrow().asked, vec![(BODY.0, 0.25)]);
    assert_eq!(vars(&mut run, "floaty").0, 1, "the run went on");
}

/// A read is the engine's scale, none when it gives none (a body no player
/// controls).
#[test]
fn a_read_is_the_engines_scale_or_none() {
    let Some(backend) = backend() else { return };
    let linked = build_one(&backend, READ_SRC);
    let e = engine_of(Some(0.5));
    let mut run = Run::new(&linked, host(&backend, &linked, "scale", &e));
    run.dispatch("Scale", "use", BODY, BODY).unwrap();
    assert_eq!(vars(&mut run, "scale"), (0, 0.5));
    let e = engine_of(None);
    let mut run = Run::new(&linked, host(&backend, &linked, "scale", &e));
    run.dispatch("Scale", "use", BODY, BODY).unwrap();
    assert_eq!(vars(&mut run, "scale"), (1, 0.0));
}

/// Every refusal of a set fails the run, saying what wasn't done and why.
#[test]
fn each_refusal_of_a_set_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = build_one(&backend, FLOAT_SRC);
    for (refusal, said) in [
        (("no-body", None), "the entity is gone"),
        (("other", Some("no-player")), "no-player"),
        (("other", Some("invalid-value")), "invalid-value"),
        (("other", Some("not-permitted")), "not-permitted"),
    ] {
        let e = engine_of(Some(1.0));
        e.borrow_mut().refuse = Some(refusal);
        let mut run = Run::new(&linked, host(&backend, &linked, "floaty", &e));
        let out = run.dispatch("Floaty", "use", BODY, BODY);
        assert!(out.is_err(), "{refusal:?}: the run fails, but {out:?}");
        let why = run.host().failing.last().cloned().unwrap_or_default();
        assert!(why.contains("the body's gravity wasn't set"), "{why}");
        assert!(why.contains(said), "{refusal:?}: {why}");
    }
}

/// Server code's: a set changes the world (no read-only context, the server's in
/// predicted code) and a read is a read the server answers; client code has
/// neither.
#[test]
fn it_is_server_codes_and_predicted_code_sets_it_in_a_server_block() {
    let Some(backend) = backend() else { return };
    let r = &backend.resolved;
    let member = |target: &str| {
        backend
            .prelude
            .all_members()
            .find(|m| m.target.as_deref() == Some(target))
            .unwrap_or_else(|| panic!("{target}"))
            .id
    };
    let set = member("Entity.set_movement_gravity");
    assert!(!r.reads[&set]);
    assert!(!r.client[&set]);
    assert_eq!(r.predicted[&set], patina_sema::prelude::Predicted::Server);
    let get = member("Entity.movement_gravity");
    assert!(r.reads[&get]);
    assert!(!r.client[&get]);
    assert_eq!(r.predicted[&get], patina_sema::prelude::Predicted::Server);

    let predicted = |body: &str| {
        format!(
            "component Jumpy {{\n    sync var n = 0\n\n    predicted on press(@game:cast) {{\n        {body}\n    }}\n}}\n"
        )
    };
    // Outside `server { }`: the player's machine can't set it.
    let outside = build(
        &backend,
        &[("mod.pta", &predicted("entity.movement.gravity = 0.5"))],
    );
    let (code, msg) = first_error(&outside);
    assert_eq!(code, "P0835", "{msg}");
    // Inside: the server sets it, and the player's machine predicts from it.
    let inside = build(
        &backend,
        &[(
            "mod.pta",
            &predicted("server { entity.movement.gravity = 0.5 }"),
        )],
    );
    assert!(
        inside.diagnostics.iter().all(|d| !d.is_error()),
        "{:?}",
        inside.diagnostics
    );
    // Client code is refused it.
    let src = "client component Hop {\n    on frame(dt: time) {\n        entity.movement.gravity = 0.5\n    }\n}\n";
    let (code, msg) = first_error(&build(&backend, &[("hop.pta", src)]));
    assert_eq!(code, "P0854", "{msg}");
}

/// A mod whose `mod.toml` doesn't ask for `entity.movement` is refused at the build.
#[test]
fn a_set_needs_entity_movement_in_the_mods_uses() {
    let Some(backend) = backend() else { return };
    let built = |manifest: &str| {
        let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
        db.set_assets(assets());
        db.set_uses(patina_manifold::package::uses_of_mod_toml(manifest));
        db.set_manifest(Some(manifest.to_string()));
        db.set_file("scripts/floaty.pta", FLOAT_SRC.to_string());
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
    assert!(errors[0].1.contains("`entity.movement`"), "{errors:?}");
    let with = built("[package]\nid = \"game\"\n\n[permissions]\nuses = [\"entity.movement\"]\n");
    assert!(
        with.diagnostics.iter().all(|d| !d.is_error()),
        "{:?}",
        with.diagnostics
    );
}

/// An engine without `movement_gravity` (and its two members): a mod that reads or
/// sets a body's gravity isn't built, and says why; one that does neither builds.
#[test]
fn an_engine_without_movement_settings_builds_no_mod_that_uses_them() {
    let Some(engine) = engine() else { return };
    let mut bundle =
        patina_host::HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    bundle
        .description
        .features
        .insert("movement_gravity".into(), false);
    let entity = bundle
        .description
        .kinds
        .get_mut("Entity")
        .expect("the host's Entity");
    for m in ["movement_gravity", "set_movement_gravity"] {
        assert!(
            entity.members.remove(m).is_some(),
            "this engine has `Entity.{m}`"
        );
    }
    let backend = std::sync::Arc::new(Backend::new(bundle).expect("a backend"));
    let want = "this engine gives a mod no movement setting to change (`movement_gravity`)";
    for src in [FLOAT_SRC, READ_SRC] {
        let said: Vec<String> = build(&backend, &[("mod.pta", src)])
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
