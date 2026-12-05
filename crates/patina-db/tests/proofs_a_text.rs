//! Decided rules of "Networking and UI" (docs/decisions.md) about text, built through
//! every stage against Manifold's real host bundle and run on a scripted host. Fails
//! without an engine.
//!
//! - a text var's kind is the engine's `List(U8)` with the role `Text`;
//! - a text printed on an engine whose log takes words only (no `log-text`, E5) is
//!   written to the script log as its message's key (on one that has it, its key and
//!   arguments: `text_screens.rs`);
//! - a block's `on screen_closed` on an engine without `block_screen_closed` isn't
//!   built, and the build says which feature it lacks.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use patina_host::{HostBundle, Value};
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use review_backend_support::*;

const SIGN: &str = "component Sign {
    sync var words: text = \"hello\"
    var said = 0

    on use(other) {
        let n = 3
        let counted: text = \"{n} words\"
        print(counted)
        print(words)
        said += 1
    }
}
";

/// A text var is declared as the engine's `List(U8)` (the message's bytes) with the
/// role `Text` at its path, so a screen shows it translated.
#[test]
fn a_text_var_is_declared_as_bytes_with_the_role_text() {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("sign.pta", SIGN)]));
    let decls = declared(&backend, &l);
    let public = schema_of(&decls, "sign--public");
    let words = &public.iter().find(|(n, _)| n == "words").expect("words").1;
    assert_eq!(
        format!("{words:?}"),
        format!("{:?}", Value::variant("List", Value::unit("U8"))),
    );
    let roles: Vec<(String, String, String)> = items(at(&decls, "script.field_roles"))
        .iter()
        .map(|r| {
            let role = match at(r, "role") {
                Value::Variant(n, _) => n.clone(),
                other => format!("{other:?}"),
            };
            (
                text(at(r, "component")).to_string(),
                text(at(r, "field")).to_string(),
                role,
            )
        })
        .collect();
    assert!(
        roles.contains(&("sign--public".into(), "words".into(), "Text".into())),
        "{roles:?}"
    );
}

/// `print` of a text writes the message's key to the script log on an engine whose
/// log takes words only (one built before `diagnostics.log-text`, E5): the words
/// aren't carried in the module.
#[test]
fn a_printed_text_writes_its_key() {
    let backend = backend_without_log_text();
    let l = linked(build(&backend, &[("sign.pta", SIGN)]));
    let decls = declared(&backend, &l);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("sign")), default_of(&decls, "sign"));
    h.parts.insert(
        (4, part("sign--public")),
        default_of(&decls, "sign--public"),
    );
    let lines: Rc<RefCell<Vec<String>>> = Rc::default();
    let seen = Rc::clone(&lines);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        seen.borrow_mut()
            .push(String::from_utf8_lossy(&cx.bytes(args[1], args[2])).into_owned());
        Ok(vec![])
    });
    let mut run = Run::new(&l, h);
    run.dispatch("Sign", "use", (4, 40), (5, 50)).unwrap();
    let lines = lines.borrow();
    assert_eq!(lines.len(), 2, "{lines:?}");
    for line in lines.iter() {
        assert!(line.starts_with("game."), "a message's key: {line}");
        assert!(!line.contains(' '), "a key, not words: {line}");
        assert!(!line.contains("words") && !line.contains("hello"), "{line}");
    }
    assert_ne!(lines[0], lines[1], "each text its own key");
}

/// The engine's bundle without `diagnostics.log-text`, as an engine built before it.
fn backend_without_log_text() -> Arc<Backend> {
    let mut bundle =
        HostBundle::read_manifold_checkout(&engine().expect("an engine")).expect("the host bundle");
    for (_, files) in &mut bundle.wit.packages {
        for (_, text) in files.iter_mut() {
            *text = text
                .lines()
                .filter(|l| !l.trim_start().starts_with("log-text:"))
                .map(|l| {
                    format!(
                        "{l}
"
                    )
                })
                .collect();
        }
    }
    Arc::new(Backend::new(bundle).expect("the backend"))
}

/// The engine's bundle with `features` off, as an engine built before them says.
fn backend_without(features: &[&str]) -> Arc<Backend> {
    let mut bundle =
        HostBundle::read_manifold_checkout(&engine().expect("an engine")).expect("the host bundle");
    for f in features {
        bundle.description.features.remove(*f);
    }
    Arc::new(Backend::new(bundle).expect("the backend"))
}

/// A block that hears its screen close isn't built for an engine without
/// `block_screen_closed`, and the build names the feature; with it, it is.
#[test]
fn a_blocks_screen_close_needs_an_engine_that_tells_it() {
    const JAR_DEF: &str = r#"Block(
    name: "game:jar",
    traits: { "manifold:usable": true },
)"#;
    let src = "component Contents {
    sync var fills = 0

    pub fn fill() {
        fills += 1
    }
}

block Jar {
    needs contents: Contents

    on screen_closed(player: Player, screen: Screen) {
        contents.fill()
    }

    on use(player: Player) {
        player.open_screen(@game:jar, on: block)
    }
}
";
    let build_on = |backend: &Arc<Backend>| {
        let mut db = patina_db::Db::new(Arc::clone(backend));
        let mut a = assets();
        a.add_block(patina_manifold::block_defs::read("jar.block.ron", JAR_DEF).unwrap());
        a.add("screen", "game:jar");
        a.add("screen_subject", "game:jar#block");
        db.set_assets(a);
        db.set_file("scripts/jar.pta", src.to_string());
        db.build(MOD, &Default::default())
    };
    let with = backend().expect("an engine");
    assert!(
        with.bundle.description.features.get("block_screen_closed") == Some(&true),
        "this engine tells a block its screen closed"
    );
    linked(build_on(&with));
    let without = backend_without(&["block_screen_closed"]);
    let b = build_on(&without);
    assert!(b.linked.is_none(), "not built");
    let said: Vec<String> = b.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert!(
        said.iter().any(|m| m.contains("`block_screen_closed`")),
        "{said:#?}"
    );
}
