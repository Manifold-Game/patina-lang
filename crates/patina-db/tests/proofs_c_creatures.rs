//! Proofs of decided creature rules that no test named yet (`docs/decisions.md`,
//! Creatures; `docs/decision-proofs.md`, "Untested"). Each test names the rule it
//! proves. Against Manifold's real host bundle; without an engine it fails
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::{Backend, Linked};
use patina_sema::{Assets, Diagnostic};
use review_backend_support::{Run, assets, backend, build_with, linked, without};

fn engine() -> Arc<Backend> {
    backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/")
}

const BRAIN: &str = r#"Brain(
    id: "game:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "game:seen", filter: Unreserved)],
    memories: ["game:seen", "game:mark", "game:pal"],
    kind: Some(Full(activities: [
        (id: "game:take", tree: "game:take_tree", rank: Fixed(2), targets: Memory("game:seen"),
         considerations: [(input: Script("score"), max: 1.0)]),
    ])),
)
StateTree(id: "game:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Memory("game:seen"), stop_within: 1.0)]))
"#;

const MEMORIES: &str = r#"[
    MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "game:mark", value: Tag),
    MemoryKind(id: "game:pal", value: Entity, persist: true),
]"#;

const STYLE: &str = r#"Style(
    id: "game:tame",
    deny: ["ai.activity.combat"],
)"#;

/// The bird's assets: its brain (with `brain`'s text), memories and style.
fn bird_assets(backend: &Arc<Backend>, brain: &str) -> Assets {
    let mut a: Assets = assets();
    for (file, text) in [("bird.brain.ron", brain), ("bird.memories.ron", MEMORIES)] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::assets::add_data_file(&mut a, "data/styles/tame.ron", STYLE);
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    a
}

/// The bird's mod `game` of `src`, built on `backend` against its brain.
fn bird_with(backend: &Arc<Backend>, src: &str) -> patina_db::Build {
    build_with(backend, &[("bird.pta", src)], bird_assets(backend, BRAIN))
}

fn bird(backend: &Arc<Backend>, src: &str) -> Linked {
    linked(bird_with(backend, src))
}

/// The errors as (code, the text each points at).
fn said(src: &str, d: &[Diagnostic]) -> Vec<(&'static str, String)> {
    d.iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                src.get(d.range.start as usize..d.range.end as usize)
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect()
}

/// The bird's score, `line` first, beside `extra` members.
fn scoring(extra: &str, line: &str) -> String {
    format!(
        "component Bird {{
    needs brain: Brain
{extra}
    fn score(drop: ItemDrop) -> float {{
        {line}
        return 0.5
    }}
}}
"
    )
}

// ---- What a script can't do --------------------------------------------------------

/// `Brain.hold_look` is left out: a script's look is `entity.look_at`
/// ([host-api.md]).
#[test]
fn brain_hold_look_is_left_out() {
    let backend = engine();
    let src = "component Bird {
    needs brain: Brain

    fn score(drop: ItemDrop) -> float {
        return 0.5
    }

    fn stare(at: Vec3) {
        brain.hold_look(at)
    }
}
";
    let b = bird_with(&backend, src);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, "P0206");
    assert_eq!(errors[0].message, "a Brain has no function `hold_look`");
    // The look is the entity's.
    bird(
        &backend,
        "component Bird {
    needs brain: Brain

    fn score(drop: ItemDrop) -> float {
        return 0.5
    }

    fn stare(at: Vec3) {
        entity.look_at(at)
    }
}
",
    );
}

/// Scripts never choose the activity: `brain.activity` and `brain.target` are for
/// following along, read and never set [H6].
#[test]
fn scripts_cant_choose_the_activity() {
    let backend = engine();
    for line in [
        "brain.activity = brain.activity",
        "brain.target = brain.target",
    ] {
        let src = format!(
            "component Bird {{
    needs brain: Brain

    fn score(drop: ItemDrop) -> float {{
        return 0.5
    }}

    fn choose() {{
        {line}
    }}
}}
"
        );
        let b = bird_with(&backend, &src);
        let got = said(&src, &b.diagnostics);
        assert_eq!(got.len(), 1, "{line}: {got:?}");
        assert_eq!(got[0].0, "P0310", "{line}: {got:?}");
    }
}

/// A struct's function that doesn't act may make the calls a score makes: another
/// entity's function of the mod that computes only, and not one that changes
/// something (the rule is shared) [H3; creatures-1].
#[test]
fn a_struct_function_makes_the_same_calls_a_score_does() {
    let backend = engine();
    let with = |call: &str| {
        format!(
            "struct Judge {{
    bar: int

    fn rate(p: Entity with Bird) -> bool {{
        {call}
        return bar > 0
    }}
}}

component Bird {{
    needs brain: Brain
    var seen = 0

    pub fn even(n: int) -> bool {{
        return n == 0
    }}

    pub fn tidy() {{
        seen += 1
    }}

    fn score(drop: ItemDrop) -> float {{
        return 0.5
    }}
}}
"
        )
    };
    let reads = with("if p.Bird.even(bar) { return true }");
    bird(&backend, &reads);
    let changes = with("p.Bird.tidy()");
    let b = bird_with(&backend, &changes);
    let got = said(&changes, &b.diagnostics);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].1.contains("tidy"), "at the call: {got:?}");
}

// ---- Events a brain hears ----------------------------------------------------------

/// A brain hears its own mod's events only: another mod's is P0484 [H6;
/// creatures-1].
#[test]
fn another_mods_event_is_refused_with_p0484() {
    let backend = engine();
    let mut dep = Db::new(Arc::clone(&backend));
    dep.set_assets(assets());
    dep.set_file(
        "scripts/gong.pta",
        "pub component Gong {
    pub event rang()

    pub fn ring() {
        emit rang()
    }
}
"
        .to_string(),
    );
    let built = dep.build("gongs", &Default::default());
    assert!(!built.has_errors(), "{:#?}", built.diagnostics);
    let surface = dep.interface("gongs");
    let brain = BRAIN.replace(
        "kind: Some(",
        "impulses: [(on: Event([Script(\"gongs:rang\")]), activity: Some(\"game:take\"), rank: 4)],\n    kind: Some(",
    );
    let src = scoring("", "");
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(bird_assets(&backend, &brain));
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/bird.pta", src);
    let b = db.build("game", &Default::default());
    let codes: Vec<&str> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert_eq!(codes, ["P0484"], "{:#?}", b.diagnostics);
}

/// `emit` of an event a brain hears raises the brain's signal on the emitting
/// entity by its name alone: the event's values don't reach the brain [H6;
/// creatures-1].
#[test]
fn an_events_values_dont_reach_the_brain() {
    let backend = engine();
    let brain = BRAIN.replace(
        "kind: Some(",
        "impulses: [(on: Event([Script(\"spooked\")]), activity: Some(\"game:take\"), rank: 4)],\n    kind: Some(",
    );
    let src = "component Bird {
    needs brain: Brain
    event spooked(level: int)

    fn score(drop: ItemDrop) -> float {
        return 0.5
    }

    on use(user: Entity) {
        emit spooked(3)
    }
}
";
    let linked = linked(build_with(
        &backend,
        &[("bird.pta", src)],
        bird_assets(&backend, &brain),
    ));
    let raise = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name.ends_with("brain.raise_event"))
        .expect("the brain's signal is raised");
    // The emitting entity's lasting id and the signal's name: nothing of `level`.
    assert_eq!(raise.params.len(), 3, "{:?}", raise.params);
    let mut h = Scripted::new();
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 77);
        Ok(vec![])
    });
    h.on("manifold:entity/brain#raise-event", |cx, args| {
        cx.u8(args[args.len() - 1].i32() as u32, 0);
        Ok(vec![])
    });
    let name = raise.name.clone();
    let mut run = Run::new(&linked, h);
    let at = 6u32 << 20;
    run.m.mem.ensure(at + 16);
    run.m.mem.write(at, b"spooked").unwrap();
    run.call(&name, &[Val::I64(700), Val::I32(at as i32), Val::I32(7)])
        .unwrap();
    let asked = run.m.host.asked("manifold:entity/brain#raise-event");
    assert_eq!(asked.len(), 1);
    let a = &asked[0].args;
    // (agent, name, its length, where the answer goes): no values.
    assert_eq!(a.len(), 4, "{a:?}");
    assert_eq!(a[0], Val::I64(77));
    let name = run
        .m
        .mem
        .read(a[1].i32() as u32, a[2].i32() as u32)
        .unwrap();
    assert_eq!(name, b"spooked");
}

// ---- `brain.style` -----------------------------------------------------------------

const STYLED: &str = "component Bird {
    needs brain: Brain

    fn score(drop: ItemDrop) -> float {
        return 0.5
    }

    fn calm() {
        brain.style = @game:tame
    }

    fn wild() {
        brain.style = none
    }
}
";

/// A host whose `set-style` answers `ok`, or `no-agent` (a body with no brain).
fn style_host(brainless: bool) -> Scripted {
    let mut h = Scripted::new();
    h.on("manifold:entity/brain#set-style", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        if brainless {
            // `err(no-agent)`.
            cx.u8(rp, 1);
            cx.u8(rp + 4, 0);
        } else {
            cx.u8(rp, 0);
        }
        Ok(vec![])
    });
    h
}

/// `brain.style = none` clears the style: the engine's `set-style` is given no key
/// [creatures-1, E1].
#[test]
fn a_style_set_to_none_is_cleared() {
    let backend = engine();
    let linked = bird(&backend, STYLED);
    let mut run = Run::new(&linked, style_host(false));
    run.call(
        "patina.host.brain.set_style",
        &[
            Val::I64(5),
            Val::I64(50),
            Val::I32(0),
            Val::I32(0),
            Val::I32(0),
        ],
    )
    .unwrap();
    let asked = run.m.host.asked("manifold:entity/brain#set-style");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].args[0], Val::I64(5), "the creature");
    assert_eq!(
        asked[0].args[1],
        Val::I32(0),
        "no style: {:?}",
        asked[0].args
    );
    // And the script's `= none` is that call with no key.
    let wild = patina_ir::print::function(
        linked
            .pir
            .functions
            .iter()
            .find(|f| f.name.ends_with("Bird.wild"))
            .expect("wild"),
    );
    assert!(wild.contains("patina.host.brain.set_style"), "{wild}");
}

/// Setting a style on a body with no brain fails the run at the line, in words
/// [creatures-1, E1].
#[test]
fn a_style_set_on_a_body_with_no_brain_fails_the_run() {
    let backend = engine();
    let linked = bird(&backend, STYLED);
    let mut run = Run::new(&linked, style_host(true));
    let at = 6u32 << 20;
    run.m.mem.ensure(at + 16);
    run.m.mem.write(at, b"game:tame").unwrap();
    let out = run.call(
        "patina.host.brain.set_style",
        &[
            Val::I64(5),
            Val::I64(50),
            Val::I32(1),
            Val::I32(at as i32),
            Val::I32(9),
        ],
    );
    assert!(out.is_err(), "the run fails");
    let said = run.m.host.failing.join(" / ");
    assert!(said.contains("style wasn't set"), "{said}");
}

/// Against an engine without `brain_style`, a mod that names a style isn't built,
/// and says why [creatures-1, E1].
#[test]
fn a_style_against_an_engine_without_brain_style_is_not_built() {
    let older = without(&["brain_style"]).expect("an engine");
    let b = bird_with(&older, STYLED);
    assert!(b.linked.is_none(), "it isn't built");
    let words: Vec<&str> = b.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert!(
        words.iter().any(|w| w.contains("brain_style")),
        "{words:#?}"
    );
    // A bird that names no style builds against it.
    bird(
        &older,
        "component Bird {
    needs brain: Brain

    fn score(drop: ItemDrop) -> float {
        return 0.5
    }
}
",
    );
}

// ---- a memory of a list ------------------------------------------------------------

/// A list longer than its memory kind holds fails the run, in words, before the
/// engine is asked to keep it [creatures-1b: a memory of a list of entities].
#[test]
fn a_list_longer_than_its_kind_holds_fails_the_run() {
    let backend = engine();
    let memories = MEMORIES.replace(
        "MemoryKind(id: \"game:pal\"",
        "MemoryKind(id: \"game:flock\", value: EntityList(3)),\n    MemoryKind(id: \"game:pal\"",
    );
    let brain = BRAIN.replace("\"game:pal\"]", "\"game:pal\", \"game:flock\"]");
    let mut a: Assets = assets();
    for (file, text) in [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", memories.as_str()),
    ] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    let src = "component Bird {
    needs brain: Brain

    fn score(drop: ItemDrop) -> float {
        return 0.5
    }

    fn gather(a: Entity, b: Entity, c: Entity, d: Entity) {
        brain.remember(@game:flock, value: [a, b, c, d])
    }
}
";
    let linked = linked(build_with(&backend, &[("bird.pta", src)], a));
    let remember = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name.starts_with("patina.host.brain.remember.list"))
        .expect("a list memory's glue")
        .name
        .clone();
    assert_eq!(remember, "patina.host.brain.remember.list3");
    let remember_with = |n: i32| {
        let mut h = Scripted::new();
        h.on("manifold:entity/entity#resolve-id", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, 77);
            Ok(vec![])
        });
        h.on("manifold:entity/brain#remember", |cx, args| {
            cx.u8(args[args.len() - 1].i32() as u32, 0);
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        let (key, rows) = (6u32 << 20, (6u32 << 20) + 64);
        run.m.mem.ensure(rows + 256);
        run.m.mem.write(key, b"game:flock").unwrap();
        let out = run.call(
            &remember,
            &[
                Val::I64(5),
                Val::I64(50),
                Val::I32(key as i32),
                Val::I32(10),
                Val::I32(rows as i32),
                Val::I32(n),
                Val::I32(0),
                Val::F64(0.0),
            ],
        );
        (out.is_ok(), run.m.host.failing.join(" / "))
    };
    let (ok, said) = remember_with(4);
    assert!(!ok, "four entities where the kind holds three fail the run");
    assert!(
        said.contains("the memory holds at most 3 entities, and this list has more"),
        "{said}"
    );
    let (_, said) = remember_with(3);
    assert!(!said.contains("holds at most"), "three fit: {said}");
}
