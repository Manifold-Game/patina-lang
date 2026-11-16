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
        // A placed thing's lasting id is an `I64`.
        Bytes::default().int(77).done(),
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
}
