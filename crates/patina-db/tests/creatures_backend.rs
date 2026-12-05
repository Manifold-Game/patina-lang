//! Rung 12, stage 5: a creature's hooks on Manifold [H2 to H5]. The mod declares
//! each hook (`ScriptDecls.brain_hooks`) and its functions with what they read and
//! write; each entry, called as the engine calls it with a postcard
//! `HookCallWire` (a task's resume and stop: `TaskCallWire`), runs on the agent's
//! frames and answers a postcard `HookAnswerWire`. Run on a scripted host.

mod review_backend_support;

use std::sync::Arc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::decls::type_id;
use patina_manifold::{Backend, Linked};
use patina_sema::Assets;
use review_backend_support::*;

const BRAIN: &str = r#"Brain(
    id: "game:bird",
    senses: [Items(radius: 8.0, interval_ticks: 20, write: "game:seen", filter: Unreserved)],
    memories: ["game:seen"],
    kind: Some(Full(activities: [
        (id: "game:take", tree: "game:take_tree", rank: Fixed(2), targets: Memory("game:seen"),
         considerations: [(input: Script("weigh"), max: 1.0)]),
        (id: "game:rest", tree: "game:rest_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("tired"), max: 1.0)]),
    ])),
)
StateTree(id: "game:take_tree", root: State(name: "go",
    tasks: [MoveTo(target: Script("perch"), stop_within: 1.0), Script("fetch")]))
StateTree(id: "game:rest_tree", root: State(name: "rest",
    tasks: [Script("nap")]))
"#;

const MEMORIES: &str = r#"[MemoryKind(id: "game:seen", value: Entity, ttl: Some(2.0))]"#;

const BIRD: &str = "component Bird {
    let perch: Marker
    var seen = 0
    var naps = 0
    fn weigh(drop: Entity) -> int {
        if seen > 2 { return 3 }
        return 1
    }
    fn tired() -> float { return 0.25 }
    fn fetch(drop: Entity) -> Outcome {
        defer { naps += 10 }
        wait 1s
        naps += 1
        return .done
    }
    fn nap() -> Outcome { return .failed(.full) }
}
";

/// The agent, its lasting id, and the drop its brain hands a hook.
const AGENT: u64 = 4;
const AGENT_ID: u64 = 40;
const DROP: u64 = 5;

fn bird(backend: &Arc<Backend>) -> Linked {
    let mut a: Assets = assets();
    for (file, text) in [("bird.brain.ron", BRAIN), ("bird.memories.ron", MEMORIES)] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    linked(build_with(backend, &[("bird.pta", BIRD)], a))
}

/// A host whose agent carries the bird, `seen` and `naps` as given, its perch the
/// placed thing 77 (entity 9 now), and every entity's lasting id ten times its
/// handle.
fn host(backend: &Backend, linked: &Linked, seen: i64, naps: i64) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &declared(backend, linked), AGENT, false);
    h.parts.insert(
        (AGENT, part("bird")),
        Bytes::default().int(seen).int(naps).done(),
    );
    h.parts.insert(
        (AGENT, part("bird--settings")),
        // A placed thing is the engine's entity reference: a handle (none here),
        // then its lasting id.
        Bytes::default().uint(0).uint(77).done(),
    );
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, args[0].i64() as u64 * 10);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(args[0].i64() == 77));
        cx.u64(rp + 16, 9);
        Ok(vec![])
    });
    h.on("manifold:core/diagnostics#log", |_, _| Ok(vec![]));
    h
}

/// A `HookCallWire`: the agent, its target (an entity's handle, or none), the tick.
fn call_wire(target: Option<u64>, now: u64) -> Vec<u8> {
    let mut out = Vec::new();
    varint(AGENT, &mut out);
    varint(AGENT_ID, &mut out);
    varint(1, &mut out);
    match target {
        Some(h) => {
            varint(1, &mut out);
            varint(h, &mut out);
        }
        None => varint(0, &mut out),
    }
    varint(now, &mut out);
    varint(0, &mut out);
    varint(0, &mut out);
    out
}

/// A `TaskCallWire`: the call and the frames the task handed back.
fn task_wire(now: u64, frames: &[u8]) -> Vec<u8> {
    let mut out = call_wire(None, now);
    varint(frames.len() as u64, &mut out);
    out.extend_from_slice(frames);
    out
}

const INPUT: u32 = 5 << 20;

/// The engine's call of hook entry `entry` with `args`: the bytes it answers.
fn hook(run: &mut Run<'_>, entry: &str, args: &[u8]) -> Vec<u8> {
    run.m.mem.ensure(INPUT + args.len() as u32 + 8);
    run.m.mem.write(INPUT, args).unwrap();
    let out = run
        .call(
            &format!("patina.hook.{entry}"),
            &[
                Val::I32(1),
                Val::I32(INPUT as i32),
                Val::I32(args.len() as i32),
            ],
        )
        .unwrap_or_else(|e| panic!("{entry}: {e:?}"));
    let bytes = run
        .m
        .mem
        .read(out[0].i32() as u32, out[1].i32() as u32)
        .unwrap()
        .to_vec();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    bytes
}

fn read_varint(b: &[u8], at: &mut usize) -> u64 {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let byte = b[*at];
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return v;
        }
    }
}

/// A task's poll, after its answer's tag: `Ok((frames, wake))` paused, or
/// `Err(None)` done, `Err(Some(code))` failed.
fn poll(b: &[u8]) -> Result<(Vec<u8>, u64), Option<u64>> {
    let mut at = 1;
    match b[at] {
        0 => {
            at += 1;
            let n = read_varint(b, &mut at) as usize;
            let frames = b[at..at + n].to_vec();
            at += n;
            Ok((frames, read_varint(b, &mut at)))
        }
        1 => Err(None),
        _ => {
            at += 1;
            Err(Some(read_varint(b, &mut at)))
        }
    }
}

fn fail(backend: &Backend, name: &str) -> u64 {
    backend
        .hooks
        .fail_codes
        .iter()
        .position(|c| c == name)
        .unwrap() as u64
}

/// A brain hook's declaration: its name, shape, function, resume and stop.
type Row = (String, String, u64, Option<u64>, Option<u64>);

#[test]
fn hooks_are_declared_with_their_functions() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let decls = declared(&backend, &linked);
    let id = |f: &str| type_id(&format!("{MOD}::Bird.{f}"));
    let mut rows: Vec<Row> = items(at(&decls, "script.brain_hooks"))
        .iter()
        .map(|r| {
            let opt = |v: &Value| match v {
                Value::Option(Some(x)) => Some(uint(x)),
                _ => None,
            };
            (
                text(at(r, "name")).to_string(),
                match at(r, "shape") {
                    Value::Variant(n, _) => n.clone(),
                    other => format!("{other:?}"),
                },
                uint(at(r, "function")),
                opt(r.field("resume").unwrap()),
                opt(r.field("stop").unwrap()),
            )
        })
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            (
                "fetch".into(),
                "Task".into(),
                id("fetch#start"),
                Some(id("fetch#resume")),
                Some(id("fetch#stop"))
            ),
            (
                "nap".into(),
                "Task".into(),
                id("nap#start"),
                Some(id("nap#resume")),
                Some(id("nap#stop"))
            ),
            (
                "perch".into(),
                "Target".into(),
                id("perch#hook"),
                None,
                None
            ),
            ("tired".into(), "Score".into(), id("tired#hook"), None, None),
            ("weigh".into(), "Score".into(), id("weigh#hook"), None, None),
        ]
    );
    // Each function is the host's to call, with the parts it reads and writes: a
    // score reads its part and writes nothing.
    let functions = items(at(&decls, "calls.functions"));
    let weigh = functions
        .iter()
        .find(|f| uint(at(f, "id")) == id("weigh#hook"))
        .expect("weigh's function");
    assert_eq!(text(at(weigh, "name")), format!("{MOD}::Bird.weigh#hook"));
    assert!(
        items(at(weigh, "access.write_components")).is_empty(),
        "{weigh:?}"
    );
    assert!(
        items(at(weigh, "access.read_components")).contains(&Value::Uint(part("bird"))),
        "{weigh:?}"
    );
    let fetch = functions
        .iter()
        .find(|f| uint(at(f, "id")) == id("fetch#start"))
        .expect("fetch's start");
    assert_eq!(
        items(at(fetch, "access.write_components")),
        [Value::Uint(part("bird"))],
        "{fetch:?}"
    );
    // No task of the task system: a brain task's frames are the engine's.
    assert!(linked.pir.function("patina.sys.tasks").is_none());
}

/// H3: a score, a condition and a target compute only, so each runs with its mod's
/// platform domains to read only (it may look at the world, never change it), as a
/// data entry's `Script` does; a task acts, with a system's domains, written too.
#[test]
fn a_score_and_a_target_run_with_their_domains_to_read_only() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let decls = declared(&backend, &linked);
    let id = |f: &str| type_id(&format!("{MOD}::Bird.{f}"));
    let domains = items(at(&decls, "script.function_domains"));
    let of = |f: &str| -> Vec<(String, bool, bool)> {
        let row = domains
            .iter()
            .find(|d| uint(at(d, "function")) == id(f))
            .unwrap_or_else(|| panic!("{f} declares its domains: {domains:?}"));
        items(at(row, "domains"))
            .iter()
            .map(|d| {
                let name = match at(d, "domain") {
                    Value::Variant(n, None) => n.clone(),
                    other => format!("{other:?}"),
                };
                let flag = |k: &str| matches!(at(d, k), Value::Bool(true));
                (name, flag("read"), flag("write"))
            })
            .collect()
    };
    for f in ["weigh#hook", "tired#hook", "perch#hook"] {
        let ds = of(f);
        assert!(!ds.is_empty(), "{f}");
        assert!(
            ds.iter().all(|(_, read, write)| *read && !*write),
            "{f} reads only: {ds:?}"
        );
    }
    for f in ["fetch#start", "fetch#resume", "fetch#stop", "nap#start"] {
        let ds = of(f);
        assert!(
            ds.iter().all(|(_, read, write)| *read && *write),
            "{f} acts: {ds:?}"
        );
    }
}

/// Engine final list D13, D15: each hook names the component it belongs to (its
/// base part, which the engine checks an archetype has before it links the hook),
/// and a task hook every wait its frames may be at (the ones `fit` accepts, which
/// a code reload checks a waiting task against); a score's or a target's are
/// none. An engine whose `BrainHookDecl` has no such fields gets none written.
#[test]
fn hooks_name_their_component_and_a_task_its_waits() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let decls = declared(&backend, &linked);
    let hooks = items(at(&decls, "script.brain_hooks"));
    if hooks[0].field("component").is_none() {
        eprintln!("this engine's BrainHookDecl has no `component`: nothing to check");
        return;
    }
    for r in hooks {
        assert_eq!(uint(at(r, "component")), part("bird"), "{r:?}");
        let task = matches!(at(r, "shape"), Value::Variant(n, _) if n == "Task");
        let sites = items(at(r, "sites"));
        assert_eq!(!sites.is_empty(), task, "{r:?}");
        for site in sites {
            assert!(
                !text(at(site, "name")).is_empty(),
                "named for diagnostics: {site:?}"
            );
        }
    }
}

/// Engine final list D13: a paused task's frames are the engine's task encoding
/// (postcard `(u64, Vec<TaskFrame>)`: the wake, how many frames, then each
/// frame's function, site, layout and values, with nothing after), and each
/// frame is at a wait its hook declares. What the engine decodes and checks
/// against the new code's `sites` when the mod's code reloads under the task.
#[test]
fn a_paused_tasks_frames_are_at_the_waits_its_hook_declares() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let decls = declared(&backend, &linked);
    let hooks = items(at(&decls, "script.brain_hooks"));
    let Some(fetch) = hooks.iter().find(|r| text(at(r, "name")) == "fetch") else {
        panic!("fetch is declared: {hooks:?}");
    };
    if fetch.field("sites").is_none() {
        eprintln!("this engine's BrainHookDecl has no `sites`: nothing to check");
        return;
    }
    let sites: Vec<(u64, u64, u64)> = items(at(fetch, "sites"))
        .iter()
        .map(|s| {
            (
                uint(at(s, "function")),
                uint(at(s, "site")),
                uint(at(s, "layout")),
            )
        })
        .collect();
    let mut run = Run::new(&linked, host(&backend, &linked, 0, 0));
    let started = hook(&mut run, "Bird.fetch#start", &call_wire(Some(DROP), 100));
    let (frames, wake) = poll(&started).expect("paused at its wait");
    let mut p = 0;
    assert_eq!(read_varint(&frames, &mut p), wake, "the wake first");
    let n = read_varint(&frames, &mut p);
    assert!(n > 0, "a paused task keeps a frame");
    for _ in 0..n {
        let frame = (
            read_varint(&frames, &mut p),
            read_varint(&frames, &mut p),
            read_varint(&frames, &mut p),
        );
        let len = read_varint(&frames, &mut p) as usize;
        p += len;
        assert!(
            sites.contains(&frame),
            "frame (function, site, layout) {frame:?} is at a declared wait: {sites:?}"
        );
    }
    assert_eq!(p, frames.len(), "nothing after the stack");
}

#[test]
fn a_score_a_condition_and_a_target_answer() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    for (seen, want) in [(0, 1.0f32), (3, 3.0)] {
        let mut run = Run::new(&linked, host(&backend, &linked, seen, 0));
        let got = hook(&mut run, "Bird.weigh#hook", &call_wire(Some(DROP), 100));
        assert_eq!(got[0], 0, "a score");
        assert_eq!(f32::from_le_bytes(got[1..5].try_into().unwrap()), want);
        assert_eq!(got.len(), 5);
    }
    let mut run = Run::new(&linked, host(&backend, &linked, 0, 0));
    let got = hook(&mut run, "Bird.tired#hook", &call_wire(None, 100));
    assert_eq!(got, [0, 0, 0, 0x80, 0x3e], "0.25 as an f32");
    // The perch: the setting's placed thing, as its entity now.
    let got = hook(&mut run, "Bird.perch#hook", &call_wire(None, 100));
    assert_eq!(got, [2, 1, 9]);
}

#[test]
fn a_task_pauses_with_its_frames_and_carries_on() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let rate = Scripted::new().tick_rate as u64;
    let mut run = Run::new(&linked, host(&backend, &linked, 0, 0));
    let started = hook(&mut run, "Bird.fetch#start", &call_wire(Some(DROP), 100));
    assert_eq!(started[0], 6, "`Started`");
    let (frames, wake) = poll(&started).expect("paused at its wait");
    assert_eq!(wake, 100 + rate);
    // Asked early: the same frames, the same wake, nothing run.
    let early = hook(&mut run, "Bird.fetch#resume", &task_wire(110, &frames));
    assert_eq!(early[0], 7, "`Resumed`");
    assert_eq!(poll(&early), Ok((frames.clone(), wake)));
    assert_eq!(
        run.host().parts[&(AGENT, part("bird"))],
        Bytes::default().int(0).int(0).done()
    );
    // Due: it carries on, and its `defer` runs as it ends.
    let done = hook(&mut run, "Bird.fetch#resume", &task_wire(wake, &frames));
    assert_eq!((done[0], poll(&done)), (7, Err(None)));
    assert_eq!(
        run.host().parts[&(AGENT, part("bird"))],
        Bytes::default().int(0).int(11).done()
    );
}

#[test]
fn a_stopped_task_runs_its_defers_and_nothing_else() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let mut run = Run::new(&linked, host(&backend, &linked, 0, 0));
    let started = hook(&mut run, "Bird.fetch#start", &call_wire(Some(DROP), 100));
    let (frames, _) = poll(&started).expect("paused");
    let stopped = hook(&mut run, "Bird.fetch#stop", &task_wire(105, &frames));
    assert_eq!(stopped, [5], "`Stopped`");
    assert_eq!(
        run.host().parts[&(AGENT, part("bird"))],
        Bytes::default().int(0).int(10).done(),
        "its `defer`, and not the line after its wait"
    );
}

#[test]
fn a_task_that_ends_at_once_says_how() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let mut run = Run::new(&linked, host(&backend, &linked, 0, 0));
    let started = hook(&mut run, "Bird.nap#start", &call_wire(None, 100));
    assert_eq!(
        (started[0], poll(&started)),
        (6, Err(Some(fail(&backend, "full"))))
    );
}

#[test]
fn frames_the_code_no_longer_has_fail_the_task() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let mut run = Run::new(&linked, host(&backend, &linked, 0, 0));
    let started = hook(&mut run, "Bird.fetch#start", &call_wire(Some(DROP), 100));
    let (mut frames, wake) = poll(&started).expect("paused");
    // The frame's layout, as code reloaded under the task would have another:
    // its last byte before the values (a varint's last byte, bumped).
    let last = frames.len() - 1;
    let n = frames[last];
    let _ = n;
    // Wake (varint), count, function (varint), site (varint), layout (varint):
    // find the layout's end by reading them.
    let mut at = 0;
    read_varint(&frames, &mut at);
    read_varint(&frames, &mut at);
    read_varint(&frames, &mut at);
    read_varint(&frames, &mut at);
    let start = at;
    read_varint(&frames, &mut at);
    frames[start] ^= 1;
    let failed = hook(&mut run, "Bird.fetch#resume", &task_wire(wake, &frames));
    assert_eq!(
        (failed[0], poll(&failed)),
        (7, Err(Some(fail(&backend, "other"))))
    );
    assert!(!run.host().asked("manifold:core/diagnostics#log").is_empty());
    // Nothing ran.
    assert_eq!(
        run.host().parts[&(AGENT, part("bird"))],
        Bytes::default().int(0).int(0).done()
    );
    // Stopped with them: it stops, and nothing runs either.
    let stopped = hook(&mut run, "Bird.fetch#stop", &task_wire(wake, &frames));
    assert_eq!(stopped, [5]);
    assert_eq!(
        run.host().parts[&(AGENT, part("bird"))],
        Bytes::default().int(0).int(0).done()
    );
}

#[test]
fn an_agent_without_the_component_is_told_in_words() {
    let Some(backend) = backend() else { return };
    let linked = bird(&backend);
    let mut h = host(&backend, &linked, 0, 0);
    h.parts.retain(|(e, _), _| *e != AGENT);
    let mut run = Run::new(&linked, h);
    run.m.mem.ensure(INPUT + 64);
    let args = call_wire(Some(DROP), 100);
    run.m.mem.write(INPUT, &args).unwrap();
    let out = run.call(
        "patina.hook.Bird.weigh#hook",
        &[
            Val::I32(1),
            Val::I32(INPUT as i32),
            Val::I32(args.len() as i32),
        ],
    );
    assert!(out.is_err());
    assert_eq!(
        run.host().failing,
        ["the bird's brain names `weigh`, but this creature has no `Bird`"]
    );
}

// ---- A world component's function [H2] -----------------------------------------------

const SEASONS: &str = "component Seasons {
    sync var day = 0
    fn grazing_factor() -> float {
        if day < 180 { return 1.0 }
        return 0.25
    }
}
";

/// A brain file names a world component's function with `world.`: the hook is
/// declared by that name on no component, so any creature links it, and its
/// function calls the world component's on the world's carrier, as
/// `world.Seasons.grazing_factor()` in a score does [H2].
#[test]
fn a_world_components_function_is_a_hook_on_no_component() {
    let Some(backend) = backend() else { return };
    let brain = BRAIN.replace(
        "Script(\"tired\")",
        "Script(\"world.Seasons.grazing_factor\")",
    );
    let mut a: Assets = assets();
    for (file, text) in [
        ("bird.brain.ron", brain.as_str()),
        ("bird.memories.ron", MEMORIES),
    ] {
        a.add_brain_data(patina_manifold::brain_defs::read(
            file,
            text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    let linked = linked(build_with(
        &backend,
        &[("bird.pta", BIRD), ("seasons.pta", SEASONS)],
        a,
    ));
    let decls = declared(&backend, &linked);
    let row = items(at(&decls, "script.brain_hooks"))
        .iter()
        .find(|r| text(at(r, "name")) == "world.Seasons.grazing_factor")
        .expect("the world hook is declared by the name the brain file writes");
    assert!(matches!(at(row, "shape"), Value::Variant(n, _) if n == "Score"));
    assert_eq!(
        uint(at(row, "function")),
        type_id(&format!("{MOD}::world.Seasons.grazing_factor#hook"))
    );
    if row.field("component").is_some() {
        assert_eq!(uint(at(row, "component")), 0, "linked on any creature");
    }
    // The function made for it calls the world component's on another entity.
    let made = linked
        .pir
        .function("world.Seasons.grazing_factor")
        .expect("the function made for the hook");
    let body = format!("{:?}", made.body);
    assert!(
        body.contains(&patina_ir::remote_entry("Seasons.grazing_factor")),
        "{body}"
    );
    // The entry asks nothing of the creature's components.
    let entry = linked
        .pir
        .function("patina.hook.world.Seasons.grazing_factor#hook")
        .expect("the hook's entry");
    assert!(!format!("{:?}", entry.body).contains("has no `Seasons`"));
}

// ---- The magpie --------------------------------------------------------------------

const FOLDER: &str = "examples/scripts/07-creature-hook";

fn magpie(backend: &Arc<Backend>) -> patina_db::Build {
    let mut a: Assets = assets();
    for name in ["magpie.brain.ron", "magpie.memories.ron"] {
        let text = read(&format!("{FOLDER}/{name}"));
        a.add_brain_data(patina_manifold::brain_defs::read(
            name,
            &text,
            &backend.slots,
        ));
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    build_with(
        backend,
        &[("magpie.pta", &read(&format!("{FOLDER}/magpie.pta")))],
        a,
    )
}

#[test]
fn the_magpie_compiles_with_every_member_built() {
    let Some(backend) = backend() else { return };
    let b = magpie(&backend);
    // Nothing it names is unavailable on this host any more.
    let said: Vec<String> = b
        .diagnostics
        .iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    assert!(said.is_empty(), "{said:#?}");
    let linked = linked(b);
    let decls = declared(&backend, &linked);
    let mut names: Vec<String> = items(at(&decls, "script.brain_hooks"))
        .iter()
        .map(|r| text(at(r, "name")).to_string())
        .collect();
    names.sort();
    assert_eq!(names, ["hide_treasure", "nest", "shininess"]);
    // It calls the engine's creature functions, and no task system.
    for import in [
        "manifold:entity/brain@",
        "manifold:item/amounts@",
        "manifold:entity/model-pose@",
    ] {
        assert!(
            linked
                .pir
                .imports
                .iter()
                .any(|i| i.module.starts_with(import)),
            "{import}"
        );
    }
    assert!(linked.pir.function("patina.sys.tasks").is_none());
    // The component validates, and so does a mod of hooks alone.
    for c in [&linked.component, &crow(&backend).component] {
        wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
            .validate_all(c)
            .expect("the component validates");
    }
}

/// The giver: a player's body, its lasting id, the player's peer.
const BY: (u64, u64) = (7, 70);

/// The magpie's host: its parts, its nest the placed thing 77 (entity 9), one
/// player whose body is [`BY`], and every call that answers `ok` with nothing
/// answered so.
fn magpie_host(backend: &Backend, linked: &Linked) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &declared(backend, linked), AGENT, false);
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(args[0].i64() == 77));
        cx.u64(rp + 16, 9);
        Ok(vec![])
    });
    players_mocks(&mut h, backend, || {
        vec![Connected {
            peer: 3,
            high: 1,
            low: 2,
            body: Some(BY),
        }]
    });
    // A lifted stack is held value 5.
    h.on("manifold:item/amounts#lift", |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        // `result<held, amount-error>`: the error's `u64` aligns the value at 8.
        cx.u32(rp + 8, 5);
        Ok(vec![])
    });
    for ok_call in [
        "manifold:item/amounts#place",
        "manifold:entity/brain#remember",
        "manifold:entity/messages#raise",
    ] {
        h.on(ok_call, ok);
    }
    h.on("manifold:core/diagnostics#log", |_, _| Ok(vec![]));
    // Every item's key, by its dense id: a gold nugget.
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, b"base:gold_nugget");
        Ok(vec![])
    });
    // The nest is the placed thing 77: the settings part's first field, a handle
    // (none here) and then its lasting id.
    let decls = declared(backend, linked);
    let mut settings = default_of(&decls, "magpie--settings");
    settings[1] = 77;
    h.parts.insert((AGENT, part("magpie--settings")), settings);
    h
}

/// `s` written where the module's code can read it: (ptr, len).
fn put_text(run: &mut Run<'_>, at: u32, s: &str) -> (Val, Val) {
    run.m.mem.ensure(at + s.len() as u32 + 8);
    run.m.mem.write(at, s.as_bytes()).unwrap();
    (Val::I32(at as i32), Val::I32(s.len() as i32))
}

#[test]
fn a_gift_is_lifted_from_its_slot_and_handed_on() {
    let Some(backend) = backend() else { return };
    let linked = linked(magpie(&backend));
    let mut run = Run::new(&linked, magpie_host(&backend, &linked));
    let (ip, il) = put_text(&mut run, 6 << 20, "base:diamond");
    let (sp, sl) = put_text(&mut run, (6 << 20) + 64, "mouth");
    run.call(
        "patina.dispatch.Magpie.given",
        &[
            Val::I32(1),
            Val::I64(AGENT as i64),
            Val::I64(AGENT_ID as i64),
            Val::I64(BY.0 as i64),
            Val::I64(BY.1 as i64),
            ip,
            il,
            Val::I32(1),
            sp,
            sl,
            Val::I32(2),
        ],
    )
    .unwrap();
    // Lifted from the receiver's own container: section `mouth`, slot 2.
    let lift = run.m.host.asked("manifold:item/amounts#lift")[0].clone();
    let slot = run
        .m
        .mem
        .read(lift.args[0].i32() as u32, lift.args[1].i32() as u32)
        .unwrap()
        .to_vec();
    let mut want = vec![0, AGENT as u8, AGENT_ID as u8, 0, 0, 5];
    want.extend_from_slice(b"mouth");
    want.extend([0, 2]);
    assert_eq!(slot, want);
    // Put in the nest's own container (the nest is entity 9 now).
    let place = run.m.host.asked("manifold:item/amounts#place")[0].clone();
    assert_eq!(place.args[0], Val::I32(5));
    let into = run
        .m
        .mem
        .read(place.args[1].i32() as u32, place.args[2].i32() as u32)
        .unwrap()
        .to_vec();
    assert_eq!(into, [0, 9, 77]);
    // The giver remembered as an entity: its body.
    let remember = run.m.host.asked("manifold:entity/brain#remember")[0].clone();
    assert_eq!(remember.args[0], Val::I64(AGENT as i64));
    let value = run
        .m
        .mem
        .read(remember.args[3].i32() as u32, remember.args[4].i32() as u32)
        .unwrap()
        .to_vec();
    assert_eq!(value, [6, BY.0 as u8, BY.1 as u8]);
    // No `for:`: the kind's own lifetime.
    assert_eq!(remember.args[5], Val::I32(0));
    assert_eq!(run.host().journal.last(), Some(&"commit"));
}

// ---- The carry and a container, through a task ---------------------------------

const CROW_BRAIN: &str = r#"Brain(
    id: "game:crow",
    memories: [],
    kind: Some(Full(activities: [
        (id: "game:stash", tree: "game:stash_tree", rank: Fixed(1), targets: None,
         considerations: [(input: Script("keen"), max: 1.0)]),
    ])),
)
StateTree(id: "game:stash_tree", root: State(name: "stash", tasks: [Script("stash")]))
"#;

const CROW: &str = "component Crow {
    needs beak: Carrier
    let nest: Container
    fn keen() -> float { return 1.0 }
    fn stash() -> Outcome {
        defer { beak.drop_here() }
        let loot = beak.held ?? return .failed
        nest.put(beak.take()) ?? return .failed(.full)
        play_animation(@game:magpie_tuck)
        return .done
    }
}
";

fn crow(backend: &Arc<Backend>) -> Linked {
    let mut a: Assets = assets();
    a.add_brain_data(patina_manifold::brain_defs::read(
        "crow.brain.ron",
        CROW_BRAIN,
        &backend.slots,
    ));
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    linked(build_with(backend, &[("crow.pta", CROW)], a))
}

/// The crow's host, carrying drop 501; its nest has room or is full.
fn crow_host(backend: &Backend, linked: &Linked, room: bool) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &declared(backend, linked), AGENT, false);
    h.parts.insert(
        (AGENT, part("crow--settings")),
        Bytes::default().uint(0).uint(77).done(),
    );
    h.on("manifold:entity/brain#carried", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 1);
        cx.u64(rp + 8, 501);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, args[0].i64() as u64 * 10);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 9);
        Ok(vec![])
    });
    // The carried stack is held value 6: one gold nugget.
    h.on("manifold:item/amounts#take-carried", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 8, 6);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#held-kind", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.list_at(rp, 0, 4, b"base:gold_nugget");
        Ok(vec![])
    });
    h.on("manifold:item/amounts#held-value", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 1);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#place", move |cx, args| {
        let rp = args[3].i32() as u32;
        if room {
            cx.u8(rp, 0);
        } else {
            // `other("no-room")`: case 7, its words after the `u64`-aligned case.
            cx.u8(rp, 1);
            cx.u8(rp + 8, 7);
            cx.list_at(rp + 8, 7, 8, b"no-room");
        }
        Ok(vec![])
    });
    h.on("manifold:entity/brain#put-down", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 0);
        Ok(vec![])
    });
    h.on("manifold:entity/model-pose#play", ok);
    h.on("manifold:core/diagnostics#log", |_, _| Ok(vec![]));
    h
}

#[test]
fn a_task_takes_what_it_carries_into_its_container() {
    let Some(backend) = backend() else { return };
    let linked = crow(&backend);
    let mut run = Run::new(&linked, crow_host(&backend, &linked, true));
    let started = hook(&mut run, "Crow.stash#start", &call_wire(None, 100));
    assert_eq!((started[0], poll(&started)), (6, Err(None)), "`.done`");
    let place = run.m.host.asked("manifold:item/amounts#place")[0].clone();
    assert_eq!(place.args[0], Val::I32(6));
    let into = run
        .m
        .mem
        .read(place.args[1].i32() as u32, place.args[2].i32() as u32)
        .unwrap()
        .to_vec();
    assert_eq!(into, [0, 9, 77], "the nest's own container");
    let play = run.m.host.asked("manifold:entity/model-pose#play")[0].clone();
    assert_eq!(play.args[0], Val::I64(AGENT as i64));
    assert_eq!(
        run.m
            .mem
            .read(play.args[1].i32() as u32, play.args[2].i32() as u32)
            .unwrap(),
        b"game:magpie_tuck"
    );
    // The `defer` let go of what it carried, once.
    assert_eq!(run.m.host.asked("manifold:entity/brain#put-down").len(), 1);
}

#[test]
fn a_full_container_undoes_the_take_and_the_task_fails_full() {
    let Some(backend) = backend() else { return };
    let linked = crow(&backend);
    let mut run = Run::new(&linked, crow_host(&backend, &linked, false));
    let started = hook(&mut run, "Crow.stash#start", &call_wire(None, 100));
    assert_eq!(
        (started[0], poll(&started)),
        (6, Err(Some(fail(&backend, "full"))))
    );
    // The take and the put are one nested run, undone together (rule A): the
    // stack is back in the beak, and the `defer` puts it down.
    assert_eq!(run.m.host.journal, ["begin", "rollback"]);
    assert_eq!(
        run.m.host.asked("manifold:item/amounts#take-carried").len(),
        1
    );
    assert_eq!(run.m.host.asked("manifold:entity/brain#put-down").len(), 1);
    assert!(
        run.m
            .host
            .asked("manifold:entity/model-pose#play")
            .is_empty()
    );
}

#[test]
fn the_magpies_score_reads_the_drop_and_its_memory() {
    let Some(backend) = backend() else { return };
    let linked = linked(magpie(&backend));
    for (friend, want) in [(None, 1.0f32), (Some(BY), 0.0)] {
        let mut h = magpie_host(&backend, &linked);
        h.on("manifold:entity/entity#ref-of", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, args[0].i64() as u64);
            cx.u64(rp + 24, args[0].i64() as u64 * 10);
            Ok(vec![])
        });
        // Drop 501: one gold nugget (every key here is), dropped by the giver.
        h.on("manifold:item/amounts#read-drop", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 8, 3);
            cx.u32(rp + 12, 1);
            cx.u8(rp + 16, 1);
            cx.u64(rp + 24, BY.0);
            cx.u64(rp + 32, BY.1);
            Ok(vec![])
        });
        h.on("manifold:entity/brain#recall", move |cx, args| {
            let rp = args[3].i32() as u32;
            cx.u8(rp, 0);
            match friend {
                Some((e, id)) => cx.list_at(rp + 4, 1, 4, &[6, e as u8, id as u8]),
                None => cx.u8(rp + 4, 0),
            }
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        let got = hook(
            &mut run,
            "Magpie.shininess#hook",
            &call_wire(Some(501), 100),
        );
        assert_eq!(got[0], 0, "a score");
        assert_eq!(
            f32::from_le_bytes(got[1..5].try_into().unwrap()),
            want,
            "{friend:?}"
        );
        let recall = run.m.host.asked("manifold:entity/brain#recall")[0].clone();
        assert_eq!(
            run.m
                .mem
                .read(recall.args[1].i32() as u32, recall.args[2].i32() as u32)
                .unwrap(),
            b"game:friend"
        );
    }
}

/// A carried drop with no lasting id fails the run in words: a made-up id would
/// compare wrong with nothing to say why.
#[test]
fn a_carried_drop_with_no_lasting_id_fails_in_words() {
    let Some(backend) = backend() else { return };
    let linked = crow(&backend);
    let mut h = crow_host(&backend, &linked, true);
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let args = call_wire(None, 100);
    run.m.mem.ensure(INPUT + args.len() as u32 + 8);
    run.m.mem.write(INPUT, &args).unwrap();
    let out = run.call(
        "patina.hook.Crow.stash#start",
        &[
            Val::I32(1),
            Val::I32(INPUT as i32),
            Val::I32(args.len() as i32),
        ],
    );
    assert!(out.is_err(), "{out:?}");
    assert_eq!(
        run.m.host.failing,
        [patina_manifold::creature::NO_LASTING_ID]
    );
    assert!(
        run.m
            .host
            .asked("manifold:item/amounts#take-carried")
            .is_empty()
    );
}

/// The crow with a wait between what it reads of its beak and its take, and an
/// event after: the magpie's shape.
const CROW_WAITS: &str = "component Crow {
    needs beak: Carrier
    let nest: Container
    fn keen() -> float { return 1.0 }
    fn stash() -> Outcome {
        defer { beak.drop_here() }
        let loot = beak.held ?? return .failed
        wait 0.5s
        nest.put(beak.take()) ?? return .failed(.full)
        emit hid(loot.kind)
        return .done
    }
    event hid(kind: Item)
}
";

/// A drop read before a wait is kept by its lasting id and found again when the
/// task resumes: the resume reads that drop, not handle 0. Before, a value read
/// only by an `emit` after a wait was not kept, so `loot.kind` read handle 0 and
/// the engine answered `gone` (stage 8's E7 report).
#[test]
fn a_drop_read_before_a_wait_is_the_one_read_after_it() {
    let Some(backend) = backend() else { return };
    let mut a: Assets = assets();
    a.add_brain_data(patina_manifold::brain_defs::read(
        "crow.brain.ron",
        CROW_BRAIN,
        &backend.slots,
    ));
    patina_manifold::brain_defs::add_engine_kinds(&mut a);
    let linked = linked(build_with(&backend, &[("crow.pta", CROW_WAITS)], a));
    let rate = Scripted::new().tick_rate as u64;
    let mut h = crow_host(&backend, &linked, true);
    h.on("manifold:item/amounts#read-drop", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 8, 3);
        cx.u32(rp + 12, 1);
        cx.u8(rp + 16, 0);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, b"base:gold_nugget");
        Ok(vec![])
    });
    h.on("manifold:entity/messages#raise", ok);
    let mut run = Run::new(&linked, h);
    let started = hook(&mut run, "Crow.stash#start", &call_wire(None, 100));
    assert_eq!(started[0], 6, "`Started`");
    let (frames, wake) = poll(&started).expect("paused at its wait");
    assert_eq!(wake, 100 + rate / 2);
    // The carried drop is 501, lasting id 5010 (kept as a zigzag varint); found
    // again it is 9 (this host's `resolve-id`).
    let mut lasting = Vec::new();
    let mut v = 5010u64 << 1;
    while v >= 0x80 {
        lasting.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    lasting.push(v as u8);
    assert!(
        frames.windows(lasting.len()).any(|w| w == lasting),
        "the frame keeps the drop's lasting id: {frames:?}"
    );
    let done = hook(&mut run, "Crow.stash#resume", &task_wire(wake, &frames));
    assert_eq!((done[0], poll(&done)), (7, Err(None)), "`.done`");
    let reads = run.m.host.asked("manifold:item/amounts#read-drop");
    assert_eq!(reads.len(), 1);
    assert_eq!(reads[0].args[0], Val::I64(9), "the drop found again, not 0");
    let resolved = run.m.host.asked("manifold:entity/entity#resolve-id");
    assert!(
        resolved.iter().any(|r| r.args[0] == Val::I64(5010)),
        "found again by its lasting id"
    );
    assert_eq!(
        run.m.host.asked("manifold:entity/messages#raise").len(),
        1,
        "`hid` raised"
    );
}

/// [H2, X4] A `pub` component's `pub` function another mod's brain may name is
/// declared as a hook by its own name: one taking the drop a brain noticed (an
/// `ItemDrop`, as the brain check takes it) is offered as a score, so the engine
/// links `Script("taste:keen")` to it; one taking any other value is no hook.
#[test]
fn a_pub_score_taking_a_drop_is_offered_to_other_mods() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "taste.pta",
            "pub component Taste {
    let liking = 1.0

    pub fn keen(drop: ItemDrop) -> float {
        return liking
    }

    pub fn near(thing: Entity) -> float {
        return liking
    }

    pub fn of(team: Team) -> float {
        return liking
    }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let names: Vec<String> = items(at(&decls, "script.brain_hooks"))
        .iter()
        .map(|r| text(at(r, "name")).to_string())
        .collect();
    for offered in ["keen", "Taste.keen", "near", "Taste.near"] {
        assert!(names.iter().any(|n| n == offered), "{offered}: {names:?}");
    }
    assert!(!names.iter().any(|n| n == "of"), "{names:?}");
}
