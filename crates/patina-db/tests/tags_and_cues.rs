//! tags-and-cues (`specs/tags-and-cues.md`; the owner's calls of 2026-11-21): tags read
//! and changed as a list is (`entity.tags.contains`, `add`, `remove`), and a cue client
//! code keeps and stops (`Cue`, `cue.stop()`). Each mod is built against Manifold's
//! real host bundle and run on a scripted host that writes down every import. Fails
//! without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The corpus's catalog, with the tags these tests name.
fn tag_assets() -> patina_sema::Assets {
    let mut a = assets();
    for t in ["game:tag/hidden", "game:tag/keys/brass"] {
        a.add("tag", t);
    }
    a.add("particles", "game:sparks");
    a
}

fn built(backend: &std::sync::Arc<patina_manifold::Backend>, src: &str) -> patina_db::Build {
    build_with(backend, &[("mod.pta", src)], tag_assets())
}

/// The text a call was handed at `ptr`, `len`.
fn text_of(run: &Run<'_>, ptr: &Val, len: &Val) -> String {
    String::from_utf8_lossy(run.m.mem.read(ptr.i32() as u32, len.i32() as u32).unwrap())
        .into_owned()
}

// ---- tags: server code -------------------------------------------------------------

const DOOR: &str = "component Door {
    sync var opened = 0

    on use(other) {
        if other.tags.contains(@game:tag/keys/brass) { opened += 1 }
    }
}
";

/// `entity.has-tag`: `ok(answer)`, at the result's payload.
fn has_tag(h: &mut Scripted, backend: &patina_manifold::Backend, answer: bool) {
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    let ret = t
        .result_of(&format!("manifold:entity/entity@{v}"), "has-tag")
        .unwrap();
    let (po, _, _) = t.result_payload(&ret).unwrap();
    h.on("manifold:entity/entity#has-tag", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + po, u8::from(answer));
        Ok(vec![])
    });
}

#[test]
fn server_code_asks_the_engine_whether_an_entity_has_a_tag() {
    let Some(backend) = backend() else { return };
    let linked = linked(built(&backend, DOOR));
    for (answer, opened) in [(true, 1), (false, 0)] {
        let mut h = Scripted::new();
        h.parts.insert((4, part("door")), vec![]);
        h.parts
            .insert((4, part("door--public")), Bytes::default().int(0).done());
        has_tag(&mut h, &backend, answer);
        let mut run = Run::new(&linked, h);
        run.dispatch("Door", "use", (4, 40), (5, 50)).unwrap();
        let calls: Vec<(Val, Val, Val)> = run
            .host()
            .asked("manifold:entity/entity#has-tag")
            .iter()
            .map(|a| (a.args[0], a.args[1], a.args[2]))
            .collect();
        let asked: Vec<(Val, String)> = calls
            .iter()
            .map(|(e, p, n)| (*e, text_of(&run, p, n)))
            .collect();
        assert_eq!(
            asked,
            [(Val::I64(5), "game:keys.brass".to_string())],
            "the other entity, by the engine's key"
        );
        assert_eq!(
            run.host().parts[&(4, part("door--public"))],
            Bytes::default().int(opened).done()
        );
    }
}

// ---- tags: predicted code ----------------------------------------------------------

const PRESSER: u64 = 7;

const CLOAK: &str = "component Cloak {
    sync var flips = 0

    predicted on press(@game:cast) {
        if entity.tags.contains(@game:tag/hidden) {
            entity.tags.remove(@game:tag/hidden)
        } else {
            entity.tags.add(@game:tag/hidden)
        }
        flips += 1
    }
}
";

/// A predicted run's host: the cloak on [`PRESSER`], and the press's own answer of
/// whether its body has the tag.
fn cloak_host(server: bool, hidden: bool) -> Scripted {
    let mut h = Scripted::new();
    h.server = server;
    h.parts.insert((PRESSER, part("cloak")), vec![]);
    h.parts.insert(
        (PRESSER, part("cloak--public")),
        Bytes::default().int(0).done(),
    );
    h.on("manifold:entity/predicted#has-tag", move |_, _| {
        Ok(vec![Val::I32(i32::from(hidden))])
    });
    h.on("manifold:entity/predicted#set-tag", |_, _| Ok(vec![]));
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, 777);
        Ok(vec![])
    });
    h
}

#[test]
fn predicted_code_reads_and_changes_its_own_bodys_tags_through_the_press() {
    let Some(backend) = backend() else { return };
    let linked = linked(built(&backend, CLOAK));
    for server in [true, false] {
        for (hidden, on) in [(false, 1), (true, 0)] {
            let mut run = Run::new(&linked, cloak_host(server, hidden));
            run.predicted("Cloak.press@game:cast", PRESSER, Trigger::Press)
                .unwrap();
            let host = run.host();
            let asked = host.asked("manifold:entity/predicted#has-tag");
            assert_eq!(asked.len(), 1, "the press's own question");
            let (p, n) = (asked[0].args[0], asked[0].args[1]);
            let set = run
                .host()
                .asked("manifold:entity/predicted#set-tag")
                .iter()
                .map(|a| (a.args.clone(), a.depth))
                .collect::<Vec<_>>();
            assert_eq!(text_of(&run, &p, &n), "game:hidden");
            assert_eq!(set.len(), 1, "server {server}, hidden {hidden}");
            let (args, depth) = &set[0];
            assert_eq!(text_of(&run, &args[0], &args[1]), "game:hidden");
            assert_eq!(args[2], Val::I32(on), "added or removed");
            assert_eq!(*depth, 0, "outside `server {{ }}`");
            assert!(
                run.host()
                    .asked("manifold:entity/entity#has-tag")
                    .is_empty(),
                "never the server's question in a press's run"
            );
        }
    }
    // Each change is a predicted effect: a tag, by the engine's key.
    let effects = patina_manifold::effect_records::decode(&linked.pir.host_records).unwrap();
    let tags: Vec<(u8, &str, u32)> = effects
        .iter()
        .filter(|e| e.kind == 2)
        .map(|e| (e.kind, e.key.as_str(), e.pos.line))
        .collect();
    assert_eq!(tags, [(2, "game:hidden", 6), (2, "game:hidden", 8)]);
}

// ---- tags: mistakes ----------------------------------------------------------------

#[test]
fn each_tag_mistake_says_where_tags_change() {
    let Some(backend) = backend() else { return };
    for (body, want) in [
        // Another entity's tag, in predicted code: never through the press.
        (
            "predicted on press(@game:cast) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        server {
            if let other = hit.entity { other.tags.add(@game:tag/hidden) }
        }
    }",
            (
                "P0825",
                "`add` changes a tag only on the player's own body (`entity`): the engine changes a tag through the press's reaction, even in `server { }`",
            ),
        ),
        // In `server { }`, the two machines would disagree.
        (
            "predicted on press(@game:cast) {
        server { entity.tags.remove(@game:tag/hidden) }
    }",
            (
                "P0826",
                "`remove` in `server { }` would change the tag on the server only, and the player's machine skips the block, so the two machines would disagree",
            ),
        ),
        // A handler that isn't predicted has no press to change it through.
        (
            "on use(other) {
        entity.tags.add(@game:tag/hidden)
    }",
            (
                "P0825",
                "`add` changes a tag through a press's reaction: only predicted code changes one, on its own body",
            ),
        ),
    ] {
        let src = format!("component Spy {{\n    sync var n = 0\n\n    {body}\n}}\n");
        let b = built(&backend, &src);
        let (code, message) = first_error(&b);
        assert_eq!((code, message.as_str()), want, "{body}");
    }
}

#[test]
fn another_entitys_tags_are_read_in_a_server_block_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let src = "component Spy {
    sync var n = 0
    sync var friend: Entity? = none

    predicted on press(@game:cast) {
        server {
            if let f = friend {
                if f.tags.contains(@game:tag/hidden) { print(\"hidden\") }
            }
        }
        if entity.tags.contains(@game:tag/hidden) { n += 1 }
    }
}
";
    let b = built(&backend, src);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    // Outside the block, another entity's: the server's to read.
    let src = src.replace(
        "        if entity.tags.contains(@game:tag/hidden) { n += 1 }\n",
        "        if let f = friend {\n            if f.tags.contains(@game:tag/hidden) { n += 1 }\n        }\n",
    );
    let b = built(&backend, &src);
    let (code, message) = first_error(&b);
    assert_eq!(code, "P0845", "{message}");
    assert!(
        message.contains("`contains` is predicted only on the player's own body"),
        "{message}"
    );
}

#[test]
fn client_code_has_no_tags() {
    let Some(backend) = backend() else { return };
    let src = "client component Glow {
    var lit = 0

    on frame {
        if entity.tags.contains(@game:tag/hidden) { lit += 1 }
    }
}
";
    let b = built(&backend, src);
    let e = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(e.code, "P0854");
    assert!(
        e.help
            .as_deref()
            .is_some_and(|h| h.contains("client code has no entity's tags")),
        "{e:#?}"
    );
}

// ---- cues: client code keeps one ---------------------------------------------------

/// A client's frame, answered: the entities carrying the component and the pose's
/// socket at [`HAND`].
fn client_host(h: &mut Scripted, backend: &patina_manifold::Backend, carriers: Vec<u64>) {
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
            let p = cx.alloc(&bytes);
            cx.u32(rp, p);
            cx.u32(rp + 4, carriers.len() as u32);
            Ok(vec![])
        },
    );
    let ret = t
        .result_of(&format!("manifold:entity/model-pose@{v}"), "frame-of")
        .unwrap();
    let (po, answer, _) = t.result_payload(&ret).unwrap();
    let (pose_at, _) = t.option_payload(&answer.unwrap()).unwrap();
    h.on("manifold:entity/model-pose#frame-of", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + po, 1);
        for (k, x) in HAND.iter().enumerate() {
            cx.u64(rp + po + pose_at + 8 * k as u32, x.to_bits());
        }
        Ok(vec![])
    });
    h.on("manifold:core/diagnostics#report", |_, _| Ok(vec![]));
}

const HAND: [f64; 3] = [1.0, 17.5, 0.25];

/// The engine's start of the client instance.
fn start(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
}

/// One frame.
fn frame(run: &mut Run<'_>) {
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

const HUM: &str = "client component Hum {
    var hum: Cue? = none
    var stops = 0

    on frame {
        if let h = hum {
            h.stop()
            hum = none
            stops += 1
        } else {
            hum = entity.play_cue(@base:door_creak, at: entity.socket(@base:hand_r))
        }
    }
}
";

#[test]
fn client_code_keeps_the_cue_it_played_and_stops_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(built(&backend, HUM));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client_host(&mut h, &backend, vec![4]);
    h.on("manifold:render/local-cues#play-sound", |_, _| {
        Ok(vec![Val::I64(7)])
    });
    h.on("manifold:render/local-cues#stop", |_, _| Ok(vec![]));
    let mut run = Run::new(&linked, h);
    start(&mut run);
    frame(&mut run);
    let kept = || Bytes::default();
    assert_eq!(
        run.host().parts[&(4, part("hum--client"))],
        kept().int(7).int(0).done(),
        "the cue's id, kept"
    );
    assert!(
        run.host()
            .asked("manifold:render/local-cues#stop")
            .is_empty()
    );
    frame(&mut run);
    let stopped: Vec<Val> = run
        .host()
        .asked("manifold:render/local-cues#stop")
        .iter()
        .map(|a| a.args[0])
        .collect();
    assert_eq!(stopped, [Val::I64(7)], "the cue it kept");
    assert_eq!(
        run.host().parts[&(4, part("hum--client"))],
        kept().int(0).int(1).done(),
        "none again, and one stop"
    );
}

#[test]
fn particles_give_a_cue_too_and_an_optional_cue_stops_through_question_dot() {
    let Some(backend) = backend() else { return };
    let src = "client component Sparks {
    var fx: Cue? = none

    on frame {
        fx?.stop()
        fx = entity.play_particles(@game:sparks, at: entity.socket(@base:hand_r))
    }
}
";
    let linked = linked(built(&backend, src));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client_host(&mut h, &backend, vec![4]);
    let next = Rc::new(RefCell::new(10i64));
    let n = Rc::clone(&next);
    h.on("manifold:render/local-cues#play-fx", move |_, _| {
        let mut id = n.borrow_mut();
        *id += 1;
        Ok(vec![Val::I64(*id)])
    });
    h.on("manifold:render/local-cues#stop", |_, _| Ok(vec![]));
    let mut run = Run::new(&linked, h);
    start(&mut run);
    frame(&mut run);
    frame(&mut run);
    let stopped: Vec<Val> = run
        .host()
        .asked("manifold:render/local-cues#stop")
        .iter()
        .map(|a| a.args[0])
        .collect();
    assert_eq!(
        stopped,
        [Val::I64(11)],
        "none at first, then the first effect"
    );
    assert_eq!(
        run.host().parts[&(4, part("sparks--client"))],
        Bytes::default().int(12).done()
    );
}

// ---- cues: mistakes ----------------------------------------------------------------

#[test]
fn a_cue_is_kept_and_stopped_only_in_client_code() {
    let Some(backend) = backend() else { return };
    // A server component's var.
    let b = built(&backend, "component Loud {\n    var hum: Cue? = none\n}\n");
    let e = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(
        (e.code, e.message.as_str()),
        (
            "P0407",
            "a component var can't be a Cue?: a cue is the machine's that played it"
        )
    );
    // Kept from server code's `play_cue`, which gives nothing.
    let b = built(
        &backend,
        "component Loud {\n    on use(other) {\n        let c = entity.play_cue(@base:door_creak, at: entity.position)\n    }\n}\n",
    );
    let e = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(e.code, "P0303");
    assert!(
        e.help
            .as_deref()
            .is_some_and(|h| h.starts_with("a cue is kept only in client code")),
        "{e:#?}"
    );
    // Stopped outside client code.
    let b = built(
        &backend,
        "component Loud {\n    fn hush(c: Cue) {\n        c.stop()\n    }\n}\n",
    );
    let (code, message) = first_error(&b);
    assert_eq!(
        (code, message.as_str()),
        (
            "P0860",
            "`stop` is client code's: a cue is the machine's that played it"
        )
    );
}

/// A mod that keeps no cue plays as before: server and predicted code's `play_cue`
/// gives nothing, and a client component's `play_cue` statement still plays.
#[test]
fn a_cue_not_kept_still_plays() {
    let Some(backend) = backend() else { return };
    let src = "client component Once {
    on frame {
        entity.play_cue(@base:door_creak, at: entity.socket(@base:hand_r))
    }
}
";
    let b = built(&backend, src);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

// ---- a saved tag (item 657) --------------------------------------------------------

/// A tag kept in a setting: saved by the engine as its registry's ref, by its key.
const KEEPER: &str = "component Keeper {
    let mark = @game:tag/keys/brass
    var matched = 0

    on use(other) {
        if mark == @game:tag/keys/brass { matched += 1 }
    }
}
";

/// A tag's value is its engine key (`@game:tag/keys/brass` is `game:keys.brass`), its
/// only identity (owner, 2026-11-22). The engine saves a tag (a setting, an item's
/// field, a creature's memory) by its key, and gives that key back: it equals the
/// literal, and the declared default is the key.
#[test]
fn a_saved_tag_reads_back_as_the_literal_it_was() {
    let Some(backend) = backend() else { return };
    let linked = linked(built(&backend, KEEPER));
    let decls = declared(&backend, &linked);
    let default_data = items(at(&decls, "server"))
        .iter()
        .flat_map(|m| items(at(m, "components")))
        .find(|c| text(at(c, "local_id")) == "keeper--settings")
        .and_then(|c| match c.field("default_data") {
            Some(patina_host::Value::Option(Some(d))) => Some(text(d).to_string()),
            _ => None,
        });
    assert_eq!(
        default_data.as_deref(),
        Some(r#"(mark: "game:keys.brass")"#)
    );
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("keeper")), Bytes::default().int(0).done());
    // The entity's own setting: dense id 3, the tag `game:keys.brass`.
    h.parts.insert(
        (4, part("keeper--settings")),
        Bytes::default().uint(3).done(),
    );
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        assert_eq!(args[2].i32(), 3);
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, b"game:keys.brass");
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Keeper", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("keeper"))],
        Bytes::default().int(1).done()
    );
}
