//! Creatures, batch 1, the items that waited on the engine (`specs/creatures-1.md`
//! items 7 to 9; engine asks E1 to E3):
//!
//! - `brain.style`, read and set, by a style's key (`@game:tame`, `data/styles/`);
//! - a memory of a tag, by the tag's key;
//! - a score that calls another entity's function that computes only.
//!
//! Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_manifold::{Backend, Linked};
use patina_sema::Assets;
use review_backend_support::*;

const BRAIN: &str = r#"Brain(
    id: "game:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "game:seen", filter: Unreserved)],
    memories: ["game:seen", "game:mark"],
    kind: Some(Full(activities: [
        (id: "game:take", tree: "game:take_tree", rank: Fixed(2), targets: Memory("game:seen")),
    ])),
)
StateTree(id: "game:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Memory("game:seen"), stop_within: 1.0)]))
"#;

const MEMORIES: &str = r#"[
    MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "game:mark", value: Tag),
]"#;

const STYLE: &str = r#"Style(
    id: "game:tame",
    deny: ["ai.activity.combat"],
)"#;

/// The bird's mod: `src`, its brain, memories and style, and the engine's kinds.
fn bird_with(backend: &Arc<Backend>, src: &str) -> patina_db::Build {
    let mut a: Assets = assets();
    for (file, text) in [("bird.brain.ron", BRAIN), ("bird.memories.ron", MEMORIES)] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::assets::add_data_file(&mut a, "data/styles/tame.ron", STYLE);
    patina_manifold::assets::add_data_file(
        &mut a,
        "data/tags/shiny.ron",
        r#"Tag(id: "game:shiny")"#,
    );
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    build_with(backend, &[("bird.pta", src)], a)
}

fn bird(backend: &Arc<Backend>, src: &str) -> Linked {
    linked(bird_with(backend, src))
}

fn has(linked: &Linked, name: &str) -> bool {
    linked.pir.function(name).is_some()
}

// ---- Item 7: `brain.style` (engine E1) ----------------------------------------------

const STYLED: &str = "component Bird {
    needs brain: Brain
    fn calm() {
        brain.style = @game:tame
    }
    fn wild() {
        brain.style = none
    }
    fn tamed() -> bool {
        return brain.style == @game:tame
    }
}
";

#[test]
fn a_brain_s_style_is_read_and_set_by_its_key() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend, STYLED);
    for name in ["patina.host.brain.style", "patina.host.brain.set_style"] {
        assert!(has(&linked, name), "no `{name}`");
    }
    // The set calls the engine's `set-style`, the read its `style`.
    let set =
        patina_ir::print::function(linked.pir.function("patina.host.brain.set_style").unwrap());
    assert!(set.contains("brain@0.2.0#set-style("), "{set}");
    let read = patina_ir::print::function(linked.pir.function("patina.host.brain.style").unwrap());
    assert!(read.contains("brain@0.2.0#style("), "{read}");
}

#[test]
fn a_style_no_data_declares_is_refused() {
    let Some(backend) = backend() else { return };
    let b = bird_with(
        &backend,
        "component Bird {
    needs brain: Brain
    fn calm() {
        brain.style = @game:feral
    }
}
",
    );
    assert_eq!(first_error(&b).0, "P0601", "{:?}", b.diagnostics);
}

#[test]
fn a_style_is_set_with_eq_and_is_a_style() {
    let Some(backend) = backend() else { return };
    let b = bird_with(
        &backend,
        "component Bird {
    needs brain: Brain
    fn calm() {
        brain.style = 3
    }
}
",
    );
    assert!(b.linked.is_none(), "a number is no style");
}

#[test]
fn a_mod_with_no_style_has_no_style_glue() {
    let Some(backend) = backend() else { return };
    let linked = bird(
        &backend,
        "component Bird {
    needs brain: Brain
    fn rouse() {
        brain.keep_awake = true
    }
}
",
    );
    assert!(!has(&linked, "patina.host.brain.style"));
    assert!(!has(&linked, "patina.host.brain.set_style"));
}

// ---- Item 8: memories of a tag (engine E2) -------------------------------------------

const MARKED: &str = "component Bird {
    needs brain: Brain
    fn mark() {
        brain.remember(@game:mark, value: @game:tag/shiny)
    }
    fn marked() -> bool {
        return brain.recall(@game:mark) == @game:tag/shiny
    }
}
";

#[test]
fn a_tag_memory_is_written_and_read_by_its_key() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend, MARKED);
    for name in [
        "patina.host.brain.remember.tag",
        "patina.host.brain.recall.tag",
    ] {
        assert!(has(&linked, name), "no `{name}`");
    }
}

/// `s` where the module's code can read it: (ptr, len).
fn put_text(run: &mut Run<'_>, at: u32, s: &str) -> (patina_interp::Val, patina_interp::Val) {
    use patina_interp::Val;
    run.m.mem.ensure(at + s.len() as u32 + 8);
    run.m.mem.write(at, s.as_bytes()).unwrap();
    (Val::I32(at as i32), Val::I32(s.len() as i32))
}

/// A host whose tag `game:shiny` is id 7, whose brain remembers mark 7 and takes
/// any memory.
fn tag_host(known: bool) -> patina_interp::scripted::Scripted {
    let mut h = patina_interp::scripted::Scripted::new();
    // `result<option<u32>, query-error>`: whether there is one at 4, the id at 8.
    h.on("manifold:entity/entity#asset-id", move |cx, args| {
        let rp = args[4].i32() as u32;
        cx.u8(rp, 0);
        let found = known && cx.text(args[2], args[3]) == "game:shiny";
        cx.u8(rp + 4, u8::from(found));
        cx.u32(rp + 8, 7);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        let key: &[u8] = if args[2].i32() == 7 {
            b"game:shiny"
        } else {
            b""
        };
        cx.list_at(rp + 4, u8::from(!key.is_empty()), 4, key);
        Ok(vec![])
    });
    h.on("manifold:entity/brain#remember", |cx, args| {
        cx.u8(args[args.len() - 1].i32() as u32, 0);
        Ok(vec![])
    });
    h.on("manifold:entity/brain#recall", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, &[4, 7]);
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick-rate", |_, _| {
        Ok(vec![patina_interp::Val::I32(20)])
    });
    h
}

#[test]
fn a_tag_is_remembered_as_its_id_and_recalled_as_its_key() {
    use patina_interp::Val;
    let Some(backend) = backend() else { return };
    let linked = bird(&backend, MARKED);
    let mut run = Run::new(&linked, tag_host(true));
    let (kp, kl) = put_text(&mut run, 6 << 20, "game:mark");
    let (tp, tl) = put_text(&mut run, (6 << 20) + 64, "game:shiny");
    run.call(
        "patina.host.brain.remember.tag",
        &[
            Val::I64(5),
            Val::I64(50),
            kp,
            kl,
            tp,
            tl,
            Val::I32(0),
            Val::F64(0.0),
        ],
    )
    .unwrap();
    // A tag's value is its key (`@game:tag/shiny` is `game:shiny`, item 657): looked
    // up as it is, and its id remembered: `Tag(7)`.
    let asked = run.m.host.asked("manifold:entity/entity#asset-id")[0].clone();
    let key = run
        .m
        .mem
        .read(asked.args[2].i32() as u32, asked.args[3].i32() as u32)
        .unwrap()
        .to_vec();
    assert_eq!(key, b"game:shiny");
    let remember = run.m.host.asked("manifold:entity/brain#remember")[0].clone();
    let value = run
        .m
        .mem
        .read(remember.args[3].i32() as u32, remember.args[4].i32() as u32)
        .unwrap()
        .to_vec();
    assert_eq!(value, [4, 7]);
    // Recalled: id 7 is the tag's key, a script's `@game:tag/shiny`.
    let got = run
        .call(
            "patina.host.brain.recall.tag",
            &[Val::I64(5), Val::I64(50), kp, kl],
        )
        .unwrap();
    assert_eq!(got[0], Val::I32(1));
    let text = run
        .m
        .mem
        .read(got[1].i32() as u32, got[2].i32() as u32)
        .unwrap()
        .to_vec();
    assert_eq!(String::from_utf8(text).unwrap(), "game:shiny");
}

#[test]
fn a_tag_this_world_lacks_fails_the_run_at_remember() {
    use patina_interp::Val;
    let Some(backend) = backend() else { return };
    let linked = bird(&backend, MARKED);
    let mut run = Run::new(&linked, tag_host(false));
    let (kp, kl) = put_text(&mut run, 6 << 20, "game:mark");
    let (tp, tl) = put_text(&mut run, (6 << 20) + 64, "game:shiny");
    let r = run.call(
        "patina.host.brain.remember.tag",
        &[
            Val::I64(5),
            Val::I64(50),
            kp,
            kl,
            tp,
            tl,
            Val::I32(0),
            Val::F64(0.0),
        ],
    );
    assert!(r.is_err(), "the run fails");
    assert!(
        run.m
            .host
            .asked("manifold:entity/brain#remember")
            .is_empty(),
        "nothing is remembered"
    );
}

// ---- Item 9: a score calling another entity's function (engine E3) -------------------

#[test]
fn another_entity_s_function_that_computes_only_writes_nothing_back() {
    let Some(backend) = backend() else { return };
    let linked = bird(
        &backend,
        "component Bird {
    needs brain: Brain
    var seen = 0
    pub fn count() -> int {
        return seen
    }
    fn peers(p: Entity with Bird) -> int {
        return p.Bird.count()
    }
}
",
    );
    let entry = patina_ir::remote_entry("Bird.count");
    let f = linked
        .pir
        .function(&entry)
        .unwrap_or_else(|| panic!("no `{entry}`"));
    let text = patina_ir::print::function(f);
    assert!(
        !text.contains("patina.frames.flush."),
        "a function that changes nothing writes nothing back: {text}"
    );
    assert!(
        backend.resolved.calls_in_read,
        "the engine runs a call's callee in `read` mode (E3)"
    );
}

/// X6, renamed data keys: a style its data lists `was: ["game:docile"]` is named by
/// the old key with a warning (P0449) and the fix, and the build is the build that
/// names it by its key now (but for the source hash in its debug section).
#[test]
fn a_renamed_style_named_by_its_old_key_is_warned_and_built_as_its_key_now() {
    let Some(backend) = backend() else { return };
    let build = |src: &str| {
        let mut a: Assets = assets();
        for (file, text) in [("bird.brain.ron", BRAIN), ("bird.memories.ron", MEMORIES)] {
            a.add_brain_data(patina_manifold::brain_defs::read(
                file,
                text,
                &backend.slots,
            ));
        }
        patina_manifold::assets::add_data_file(
            &mut a,
            "data/styles/tame.ron",
            &STYLE.replace(
                "id: \"game:tame\",",
                "id: \"game:tame\", was: [\"game:docile\"],",
            ),
        );
        patina_manifold::brain_defs::add_engine_kinds(&mut a);
        build_with(&backend, &[("bird.pta", src)], a)
    };
    let old = build(&STYLED.replace("@game:tame", "@game:docile"));
    let warned: Vec<_> = old
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0449")
        .collect();
    assert_eq!(warned.len(), 2, "{:#?}", old.diagnostics);
    assert!(
        warned[0]
            .message
            .contains("`@game:docile` was renamed `@game:tame`"),
        "{:?}",
        warned[0]
    );
    let old = linked(old);
    let now = linked(build(STYLED));
    // The `manifold.debug` section holds a hash of the source, which differs; the
    // code is compared as it ships without it.
    let code = |c: &[u8]| {
        patina_wasm::ship::shipped(c, Some(patina_manifold::DEBUG_SECTION)).expect("a component")
    };
    assert_eq!(
        code(&old.component),
        code(&now.component),
        "the same component"
    );
}

// ---- `with Brain` (F12, F13): the engine is asked whether an entity has a brain ----

const TAMER: &str = "type Creature = Entity with Brain

component Tamer {
    var tamed = 0

    on use(user: Player) {
        if let c: Creature = user.entity_within(8m) {
            c.Brain.keep_awake = true
            tamed += 1
        }
    }
}
";

/// `with Brain` builds against the engine's `brain.has-brain`: the mod imports it, and
/// its question `patina.has.Brain` is the engine's answer for the entity asked about.
#[test]
fn with_brain_asks_the_engine_whether_an_entity_has_a_brain() {
    let Some(backend) = backend() else { return };
    let built = bird_with(&backend, TAMER);
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = linked(built);
    let imported: Vec<String> = linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    assert!(
        imported
            .iter()
            .any(|i| i.starts_with("manifold:entity/brain") && i.ends_with("#has-brain")),
        "{imported:#?}"
    );
    let asks = patina_ir::lower::has_component("Brain");
    assert!(has(&linked, &asks), "the question is a function of its own");
    // The engine says entity 5 has a brain, and nothing else does.
    let mut h = patina_interp::scripted::Scripted::new();
    h.on("manifold:entity/brain#has-brain", |_, args| {
        Ok(vec![patina_interp::Val::I32(i32::from(args[0].i64() == 5))])
    });
    let mut run = Run::new(&linked, h);
    for (entity, brain) in [(5, 1), (6, 0)] {
        let got = run
            .call(&asks, &[patina_interp::Val::I64(entity)])
            .expect("it runs");
        assert_eq!(got, [patina_interp::Val::I32(brain)], "entity {entity}");
    }
    assert_eq!(run.host().asked("manifold:entity/brain#has-brain").len(), 2);
}

/// A mod that names no `Brain` in a `with` asks nothing of it: no import, no
/// question (nothing unused costs a byte).
#[test]
fn a_mod_without_with_brain_imports_no_question() {
    let Some(backend) = backend() else { return };
    let linked = bird(
        &backend,
        "component Tamer {
    var near = 0

    on use(user: Player) {
        if let c: Entity = user.entity_within(8m) {
            near += 1
        }
    }
}
",
    );
    assert!(
        !linked.pir.imports.iter().any(|i| i.name == "has-brain"),
        "no `has-brain`"
    );
    assert!(!has(&linked, &patina_ir::lower::has_component("Brain")));
}
