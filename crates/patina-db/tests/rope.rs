//! Rung 14: the grapple rope, client code (`specs/rung-14.md`). Stage 1: what a
//! `client component` may do, and what it is refused, each at its line [P6].

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use patina_sema::Assets;
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::backend;

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

fn assets() -> Assets {
    let mut a = Assets::parse(&read("examples/assets.txt"));
    engine::add_base_sockets(&mut a);
    patina_manifold::assets::finish(&mut a);
    a
}

/// A mod of one script; every error as (code, line, token, message, help).
fn errors(backend: &Arc<Backend>, text: &str) -> Vec<(String, u32, String, String, String)> {
    let mut d = Db::new(backend.clone());
    d.set_assets(assets());
    d.set_file("scripts/probe.pta", text.to_string());
    let b = d.build("game", &Default::default());
    b.diagnostics
        .iter()
        .filter(|x| x.is_error())
        .map(|x| {
            let t = d.file(&x.file).unwrap();
            let at = LineIndex::new(t).line_col(x.range.start);
            (
                x.code.to_string(),
                at.line,
                t[x.range.start as usize..x.range.end as usize].to_string(),
                x.message.clone(),
                x.help.clone().unwrap_or_default(),
            )
        })
        .collect()
}

fn codes(backend: &Arc<Backend>, text: &str) -> Vec<(String, String)> {
    errors(backend, text)
        .into_iter()
        .map(|(c, _, t, ..)| (c, t))
        .collect()
}

const HOOK: &str = r#"component Hook {
    var secret = 1
    sync(owner) var mine = 2
    sync var shown: Vec3? = none
    event ping

    fn poke() { secret += 1 }
}
"#;

fn with_hook(client: &str) -> String {
    format!("{HOOK}\n{client}")
}

/// Reading its settings and a need's `sync` var, drawing, a local sound: no error.
#[test]
fn client_code_reads_what_its_machine_has_and_draws() {
    let Some(backend) = backend() else { return };
    let got = codes(
        &backend,
        &with_hook(
            r#"client component Look {
    needs hook: Hook
    let sag = 0.15

    on frame(dt: time) {
        if let point = hook.shown {
            draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)
            draw.line(from: point, to: point)
            draw.ring(at: point, normal: point, radius: 1m)
            play_cue(@base:door_creak, at: point)
        }
    }
}
"#,
        ),
    );
    assert_eq!(got, []);
}

#[test]
fn a_var_only_the_server_has_is_refused() {
    let Some(backend) = backend() else { return };
    let got = errors(
        &backend,
        &with_hook(
            "client component Look {\n    needs hook: Hook\n    on frame {\n        let s = hook.secret\n    }\n}\n",
        ),
    );
    assert_eq!(
        got[0],
        (
            "P0856".to_string(),
            13,
            "secret".to_string(),
            "`secret` is the server's: client code can't read it".to_string(),
            "client code reads what every machine that sees the entity has: make it `sync var \
             secret` in `Hook`"
                .to_string()
        )
    );
}

/// A var only its owner's machine has is read (the owner's rule, 2026-11-24; rung 14
/// refused it, P0855). `owner_vars.rs` runs it on a machine with the part and on one
/// without.
#[test]
fn a_var_only_its_owner_has_is_read() {
    let Some(backend) = backend() else { return };
    let got = codes(
        &backend,
        &with_hook(
            "client component Look {\n    needs hook: Hook\n    on frame {\n        let s = hook.mine\n    }\n}\n",
        ),
    );
    assert_eq!(got, []);
}

#[test]
fn what_only_the_server_does_is_refused_at_its_line() {
    let Some(backend) = backend() else { return };
    for (line, token) in [
        (
            "entity.make_noise(loudness: 3)",
            "entity.make_noise(loudness: 3)",
        ),
        ("hook.poke()", "hook.poke()"),
        ("emit flash", "emit flash"),
    ] {
        let got = errors(
            &backend,
            &with_hook(&format!(
                "client component Look {{\n    needs hook: Hook\n    event flash\n    on frame {{\n        {line}\n    }}\n}}\n"
            )),
        );
        let first = got.first().unwrap_or_else(|| panic!("{line}: no error"));
        assert_eq!(
            (first.0.as_str(), first.2.as_str(), first.3.as_str()),
            (
                "P0854",
                token,
                "Client code can only change how things look."
            ),
            "{line}: {got:?}"
        );
    }
}

#[test]
fn a_client_components_var_is_its_machines_own() {
    let Some(backend) = backend() else { return };
    let got = codes(
        &backend,
        "client component Look {\n    var wobble = 0.0\n    on frame { wobble += 1.0 }\n}\n",
    );
    assert_eq!(got, [], "a var, kept by each machine");
    let got = codes(
        &backend,
        "client component Look {\n    sync var wobble = 0.0\n    on frame { }\n}\n",
    );
    assert_eq!(got[0], ("P0857".to_string(), "wobble".to_string()));
}

#[test]
fn a_server_component_cant_need_a_client_one() {
    let Some(backend) = backend() else { return };
    let got = codes(
        &backend,
        "client component Look {\n    on frame { }\n}\n\ncomponent Server {\n    needs look: Look\n}\n",
    );
    assert_eq!(got[0], ("P0858".to_string(), "Look".to_string()));
}

#[test]
fn me_is_client_codes() {
    let Some(backend) = backend() else { return };
    let got = codes(
        &backend,
        &with_hook(
            "client component Look {\n    needs hook: Hook\n    on frame {\n        if entity == me {\n            if let p = hook.shown { draw.line(from: p, to: p) }\n        }\n    }\n}\n",
        ),
    );
    assert_eq!(got, [], "client code reads `me`");
    let got = codes(
        &backend,
        "component Server {\n    on use(by: Player) {\n        let p = me\n    }\n}\n",
    );
    assert_eq!(got[0], ("P0859".to_string(), "me".to_string()));
}

#[test]
fn drawing_is_client_codes() {
    let Some(backend) = backend() else { return };
    let got = codes(
        &backend,
        "component Server {\n    on use(by: Player) {\n        draw.line(from: entity.position, to: entity.position)\n    }\n}\n",
    );
    assert_eq!(got[0].0, "P0860", "{got:?}");
}

// ---- Stage 2: the frame run in the interpreter -------------------------------------

const RUN: &str = "component Grapple {
    sync var anchor: Vec3? = none

    fn hook(at: Vec3) { anchor = at }
    fn free() { anchor = none }
}

client component GrappleRope {
    needs grapple: Grapple
    let sag = 0.15

    on frame {
        if let point = grapple.anchor {
            draw.rope(from: entity.socket(@base:hand_r), to: point, sag: sag)
        }
    }
}
";

/// The rope's `on frame` in the interpreter: nothing drawn while the grapple has no
/// anchor; once it has one, a rope from the hand's socket (an end the engine finds
/// when it draws, so nothing is asked here) to the anchor, with the setting's sag;
/// nothing again once it lets go.
#[test]
fn the_rope_draws_while_the_grapple_is_anchored() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use patina_interp::Val::{self, F64, I32};
    use patina_interp::world::World;

    let checked = manifold_front().check_with(RUN, &Assets::parse("socket base:hand_r\n"));
    let c = checked
        .compiled
        .unwrap_or_else(|| panic!("the script has errors: {:?}", checked.diagnostics));
    let mut w = World::new(&c);
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let into = Rc::clone(&asked);
    w.m.host.hook = Some(Box::new(move |name, _args, _mem| {
        into.borrow_mut().push(name.to_string());
        None
    }));
    let draws = |w: &World<'_>| -> Vec<Vec<Val>> {
        w.m.host
            .log
            .iter()
            .filter(|e| e.name == "host:Draw.rope")
            .map(|e| e.args.clone())
            .collect()
    };
    w.call("GrappleRope.frame", &[]).unwrap();
    assert!(draws(&w).is_empty(), "no anchor, no rope");

    w.call("Grapple.hook", &[F64(4.0), F64(3.0), F64(6.0)])
        .unwrap();
    w.call("GrappleRope.frame", &[]).unwrap();
    let drawn = draws(&w);
    assert_eq!(drawn.len(), 1);
    let args = &drawn[0];
    assert_eq!(
        args.len(),
        23,
        "two ends of seven values, then the sag, then the style's eight [items-screens-1]"
    );
    assert_eq!(
        args[15..],
        [
            I32(0),
            patina_interp::Val::I64(0),
            patina_interp::Val::I64(0),
            patina_interp::Val::I64(0),
            F64(0.0),
            I32(0),
            F64(0.0),
            I32(0),
        ],
        "no style named: `.brass`, no width, not on top"
    );
    assert_eq!(args[0], I32(1), "the first end is a socket");
    assert_eq!(args[6], I32(6), "named `hand_r`");
    assert_eq!(
        args[7..11],
        [I32(0), F64(4.0), F64(3.0), F64(6.0)],
        "the second is the anchor"
    );
    assert_eq!(args[14], F64(0.15), "the setting's sag");
    assert!(
        !asked.borrow().iter().any(|n| n == "Entity.socket"),
        "the hand is found when the frame is drawn: {:?}",
        asked.borrow()
    );

    w.call("Grapple.free", &[]).unwrap();
    w.call("GrappleRope.frame", &[]).unwrap();
    assert_eq!(draws(&w).len(), 1, "let go: no rope this frame");
}

/// The interpreter's front end over Manifold's prelude with no host's fail codes
/// (`Fail`'s one case `other`): what a test that reads no engine checks with.
fn manifold_front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}
