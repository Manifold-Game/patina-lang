//! Rung 7, structs and traits, against Manifold's real host bundle: the grapple
//! (`examples/scripts/08-grapple/grapple.pta`) checks and links with the base
//! library's stand-ins (`Pull`, a struct offering the prelude's `Motion`, and the
//! `entity.motion.pull` shortcut an `extend Motions` adds; the Cooldown) into one
//! module: its pull is a motion kind whose `step` the engine calls, its press and
//! its motion's end are predicted handlers, and the debug section places the
//! motion it starts. Its designed mistakes give their diagnostics word for word,
//! and each fix builds. Structs, traits and their mistakes; generics as far as
//! traits need them. Without an engine it fails
//! (`review_driver_support/engine.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic};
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

/// The grapple's folder as one mod: `grapple` as its script, beside the base
/// library's stand-ins.
fn db(backend: &Arc<Backend>, grapple: &str) -> Db {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/grapple.pta", grapple.to_string());
    db.set_file(
        "scripts/pull.pta",
        read("crates/patina-db/tests/fixtures/pull.pta"),
    );
    db.set_file(
        "scripts/cooldown.pta",
        read("crates/patina-db/tests/fixtures/cooldown.pta"),
    );
    db
}

fn grapple() -> String {
    read("examples/scripts/08-grapple/grapple.pta")
}

/// A diagnostic as (line, token, message, help, fix).
fn seen(db: &Db, d: &Diagnostic) -> (u32, String, String, String, String) {
    let text = db.file(&d.file).unwrap();
    let at = LineIndex::new(text).line_col(d.range.start);
    (
        at.line,
        text[d.range.start as usize..d.range.end as usize].to_string(),
        d.message.clone(),
        d.help.clone().unwrap_or_default(),
        d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
    )
}

fn first_error(b: &Build) -> &Diagnostic {
    b.diagnostics
        .iter()
        .find(|d| d.is_error())
        .unwrap_or_else(|| panic!("no error: {:?}", b.diagnostics))
}

fn fixed(text: &str, d: &Diagnostic) -> String {
    let mut out = text.to_string();
    for e in d.fixes[0].edits.iter().rev() {
        out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
    }
    out
}

/// The mistake's expected first error, from its `.expect.json`.
fn expected(name: &str) -> (u32, String, String, String, String) {
    let text = read(&format!(
        "examples/scripts/08-grapple/mistakes/{name}.expect.json"
    ));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    (
        v["line"].as_u64().unwrap() as u32,
        s("token"),
        s("message"),
        s("help"),
        s("fix"),
    )
}

#[test]
fn the_grapple_links_with_its_motion() {
    let Some(backend) = backend() else { return };
    let mut db = db(&backend, &grapple());
    let b = db.build("game", &Default::default());
    assert!(
        b.diagnostics.iter().all(|d| !d.is_error()),
        "{:?}",
        b.diagnostics
    );
    let linked = b.linked.expect("it links");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("the component validates");
    let pir = &linked.pir;
    let has = |name: &str| pir.functions.iter().any(|f| f.name == name);
    // The motion: the struct's step (a plain function over the struct's fields,
    // the body and the step), the entry the engine calls, and the shortcut.
    assert!(has("Pull.step"), "the struct's function");
    assert!(has("patina.motion.Pull"), "the motion kind's entry");
    assert!(has("Motions.pull"), "the extended type's function");
    assert!(has(patina_manifold::motion::MOTION_START));
    // Both predicted handlers: the press and the motion's end.
    assert!(has("patina.predicted.Grapple.press@game:grapple"));
    assert!(has("patina.predicted.Grapple.entity.motion.ended"));
    // `Pull.step` takes the struct's flat values: toward (three floats) and speed,
    // after the body's seven and the step's three (its length, its number and the
    // body's gravity, E1; base-lib-4) and the player's eleven (move and look three
    // each, rise, four buttons; P4 revised 2026-12-01), and gives a `Step`: its case,
    // `keep`'s velocity and `end`'s reason.
    let step = pir
        .functions
        .iter()
        .find(|f| f.name == "Pull.step")
        .unwrap();
    use patina_ir::ValTy::*;
    assert_eq!(
        step.params,
        vec![
            I32, I64, I64, F64, F64, F64, F64, F64, F64, F64, F64, F64, F64, I32, F64, I64, F64,
            F64, F64, F64, F64, F64, F64, F64, I32, I32, I32, I32
        ]
    );
    assert_eq!(step.results, vec![I32, F64, F64, F64, I32]);
    // The debug section places the motion's start at the shortcut's call.
    let line = grapple()
        .lines()
        .position(|l| l.contains("entity.motion.pull("))
        .unwrap()
        + 1;
    let effects = patina_manifold::effect_records::decode(&pir.host_records).unwrap();
    assert!(
        effects
            .iter()
            .any(|e| e.kind == 3 && e.key == "game:pull" && e.pos.line == line as u32),
        "{effects:?}"
    );
}

/// q1: a server-only call in predicted code, at its name, with the fix that wraps
/// it in `server { }`.
#[test]
fn q1_a_server_call_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let text = read("examples/scripts/08-grapple/mistakes/q1.pta");
    let mut d = db(&backend, &text);
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    assert_eq!(seen(&d, e), expected("q1"));
    let mut d = db(&backend, &fixed(&text, e));
    let b = d.build("game", &Default::default());
    assert!(b.linked.is_some(), "the fix builds: {:?}", b.diagnostics);
}

/// q2: a wait in predicted code; the fix removes it.
#[test]
fn q2_a_wait_in_predicted_code() {
    let Some(backend) = backend() else { return };
    let text = read("examples/scripts/08-grapple/mistakes/q2.pta");
    let mut d = db(&backend, &text);
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    assert_eq!(seen(&d, e), expected("q2"));
    let mut d = db(&backend, &fixed(&text, e));
    let b = d.build("game", &Default::default());
    assert!(b.linked.is_some(), "the fix builds: {:?}", b.diagnostics);
}

/// A struct: built by labelling its fields (a value named as the field is written
/// once, a field with a default may be left out), its fields read by name, its
/// functions called on a value; a trait it offers checked against its functions;
/// a function taking a trait, called with a struct that offers it.
#[test]
fn structs_and_traits() {
    let Some(backend) = backend() else { return };
    let src = r#"
struct Stride {
    length: distance
    count: float = 2.0

    fn total() -> distance {
        return length * count
    }
}

component Walker {
    sync var walked = 0m

    on use(player: Player) {
        let length = 1.5m
        let s = Stride(length)
        let t = Stride(length: 2m, count: 3.0)
        walked += s.total() + t.total() + s.length
    }
}
"#;
    let mut d = Db::new(backend.clone());
    d.set_file("scripts/walker.pta", src.to_string());
    let b = d.build("walk", &Default::default());
    assert!(b.linked.is_some(), "{:?}", b.diagnostics);

    // The mistakes a struct's maker meets, each at its place.
    let cases: [(&str, &str, &str); 5] = [
        (
            "let s = Stride(length)",
            "let s = Stride(length, steps: 3.0)",
            "`Stride` has no field `steps`",
        ),
        (
            "let t = Stride(length: 2m, count: 3.0)",
            "let t = Stride(count: 3.0)",
            "this `Stride` needs its `length`",
        ),
        (
            "walked += s.total() + t.total() + s.length",
            "walked += s.totl() + t.total() + s.length",
            "`Stride` has no field or function `totl`",
        ),
        (
            "        return length * count\n",
            "        world.tell(\"step\")\n        return length * count\n",
            // It may read the world; telling it something is a change [rung 13, Q1].
            "`total` only works things out: a struct's function changes nothing.",
        ),
        (
            "struct Stride {",
            "struct Stride: Motion {",
            "`Stride` offers `Motion`, so it needs `step`",
        ),
    ];
    for (from, to, want) in cases {
        let mut d = Db::new(backend.clone());
        d.set_file("scripts/walker.pta", src.replacen(from, to, 1));
        let b = d.build("walk", &Default::default());
        let e = first_error(&b);
        assert_eq!(e.message, want, "{to}");
    }
}

/// A trait's function must be exactly as the trait says; a struct passed where a
/// trait is wanted must offer it.
#[test]
fn a_motions_step_is_as_the_trait_says() {
    let Some(backend) = backend() else { return };
    let pull = read("crates/patina-db/tests/fixtures/pull.pta");
    let mut d = db(&backend, &grapple());
    d.set_file(
        "scripts/pull.pta",
        pull.replace(
            "fn step(body: Body, input: StepInput) -> Step {",
            "fn step(body: Body) -> Step {",
        ),
    );
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    assert_eq!(
        e.message,
        "`step` must be exactly as `Motion` says: `fn step(body: Body, input: StepInput) -> Step`"
    );
    let mut d = db(&backend, &grapple());
    d.set_file(
        "scripts/pull.pta",
        pull.replace("pub struct Pull: Motion {", "pub struct Pull {"),
    );
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    assert_eq!(
        e.message,
        "`start`'s `motion` is a `Motion`, but a Pull doesn't offer it"
    );
}

/// q3: client code changing game state. Word for word but the fix: "Draw the rope"
/// is the example's, which the compiler can't know; it gives none.
#[test]
fn q3_client_code_changes_only_looks() {
    let Some(backend) = backend() else { return };
    let text = read("examples/scripts/08-grapple/mistakes/q3.pta");
    let mut d = db(&backend, &grapple());
    d.set_file("scripts/grapple_rope.pta", text);
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    let (line, token, message, help, fix) = expected("q3");
    assert_eq!(seen(&d, e), (line, token, message, help, String::new()));
    assert_eq!(fix, "Draw the rope");
}

/// The rope builds (rung 14): client code reading what it needs and drawing.
#[test]
fn the_rope_builds() {
    let Some(backend) = backend() else { return };
    let mut d = db(&backend, &grapple());
    d.set_file(
        "scripts/grapple_rope.pta",
        read("examples/scripts/08-grapple/grapple_rope.pta"),
    );
    let b = d.build("game", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(b.linked.is_some());
}

/// What a motion costs in code (printed for the report): each function's body in
/// the core module, the motion's entry (one per struct offering `Motion`: the
/// monomorphised glue) beside its step (plain code), and the module with a second
/// motion added.
#[test]
fn the_cost_of_a_motion_in_code() {
    let Some(backend) = backend() else { return };
    let sizes = |core: &[u8]| -> Vec<(String, usize)> {
        use wasmparser::{Name, Parser, Payload};
        let mut imported = 0u32;
        let mut bodies = Vec::new();
        let mut names = std::collections::BTreeMap::new();
        for p in Parser::new(0).parse_all(core) {
            match p.unwrap() {
                Payload::ImportSection(r) => {
                    for i in r.into_imports() {
                        if matches!(i.unwrap().ty, wasmparser::TypeRef::Func(_)) {
                            imported += 1;
                        }
                    }
                }
                Payload::CodeSectionEntry(b) => bodies.push(b.range().len()),
                Payload::CustomSection(c) if c.name() == "name" => {
                    if let wasmparser::KnownCustom::Name(r) = c.as_known() {
                        for n in r {
                            if let Ok(Name::Function(m)) = n {
                                for x in m {
                                    let x = x.unwrap();
                                    names.insert(x.index, x.name.to_string());
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        bodies
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                let name = names
                    .get(&(i as u32 + imported))
                    .cloned()
                    .unwrap_or_default();
                (name, n)
            })
            .collect()
    };
    let mut d = db(&backend, &grapple());
    let b = d.build("game", &Default::default());
    let one = b.linked.expect("it links");
    // No trait, no cost: a mod that neither offers nor calls a trait is no larger
    // than it was before traits were built (27,988 bytes, its core 16,075).
    assert!(
        one.component.len() <= 27_988 && one.core.len() <= 16_075,
        "the grapple is {} bytes, its core {}",
        one.component.len(),
        one.core.len()
    );
    // Rung 9: nothing unused costs a byte. The grapple is 6 bytes more than it was
    // before that rung (26,082, its core 14,169), and uses what they pay for: its
    // press keeps the thing its aim hit across a wait, by its lasting id now, and
    // finds its handle again when it goes on. From engine `be7276d08` it is 2
    // bytes more (26,088 and 14,175 before): the declarations say, in a byte each,
    // that the mod has no timers and no system for them. From engine `dc0f507761`
    // it is 15 bytes more (26,090 and 14,177 before): each component declaration
    // ends with its collections' default records (E9a), none, a byte each; rung
    // 10's compiler before that engine (`11e5edc`) gives the same against it.
    // From rung 15 a mod that declares no system exports no `plugin-systems`, which
    // the engine never calls for it: 1,026 bytes less, its core 159 (26,105 and
    // 14,192 before). Re-pinned downward by the orchestrator, 2026-11-18.
    // From engine `8593242cec` (D07) the declarations, in the core's data, are v16
    // and end with the payload shapes the mod was built against: an empty list is
    // one byte (25,079 and 14,033 before). Re-pinned by the batch integration,
    // 2026-11-19.
    // N06: the declarations claim the payload shapes its code reads, `trace-hits`
    // and `trace-spec`, 98 bytes (25,080 and 14,034 before).
    // From perf-opt-1 (2026-11-19) the optimiser folds its code: 115 bytes less,
    // all of it code (25,079 and 14,033 before); then a small function inlined where
    // it is called: 3 less (24,964 and 13,918 before); then the tidy after
    // inlining: 9 less (24,961 and 13,915 before).
    // Batch B (2026-11-19): perf-opt-1's figure (against `d3bc73a70b`) plus D07's
    // byte and the N06 claims above, against `ef041bfd4f`.
    // defects-c, 2026-11-19 (25,051 and 14,005 before): a trace or an aim the engine
    // refuses fails the run in its words, and a trace outside a predicted run
    // fails instead of answering none (D50, D52), 274 bytes; the allocator says why
    // it failed, and `cabi_realloc` has its own that only traps (D61), 196.
    // D09 (25,521 and 14,475 before): built with no ledger, every part is a draft of 1:
    // the declarations list them (the engine's E1), 70 bytes, and the shape the
    // component carries marks each and gives its version, 40 more.
    // perf/cost-items (25,631 and 14,545 before): the write-back's compare eight bytes
    // at a time, then four (criterion 4's C04), 83 bytes, all of it core.
    // Engine bulk-16 (25,714 and 14,628 before): bulk-16's declarations end with `item_scopes` (an item component's handler scopes, added to
    // v16 in place), which a mod with none writes as an empty list: one byte, in the core.
    // base-lib-4 (25,715 and 14,629 before, K2c): `pub fn pull` of `extend Motions`
    // is a free function a dependent calls, its entry and declaration, 435 bytes;
    // then the step reads the body's gravity (E1), 38 more.
    // Engine bulk-18 (26,188 and 15,102 before; batch Q2): a function's declaration
    // carries `callers` (`internal fn`), none for a `pub fn`: one byte each of its four
    // declared functions (`pull` of `extend Motions` among them), in the core.
    // Engine bulk-20 (26,192 and 15,106 before; batch U): the declarations end with
    // `component_catch_ups` (catchup-countdown E-C1), which a mod with none writes as an
    // empty list: one byte, in the core.
    // P5 (night/traces `acbab745`, 2026-12-01; 26,193 and 15,107 before): `aim.trace`'s hit
    // decodes its normal and block and is seven values wider, and the call takes the
    // trace's shape: 253 bytes, all of it core.
    // P4 revised (motion-input, 2026-12-01; 26,446 and 15,360 before): the step's entry
    // decodes the player's input after gravity (32 bytes of the call, eleven values)
    // and passes it to the step: 256 bytes, all of it core.
    // K1c (motions, 2026-12-04): the checker names a motion's kind whole (`game:pull`), so
    // the start no longer copies the mod's prefix before it: 45 bytes fewer, all of it core.
    // hits-spawns (the owner's decision 6, 2026-12-04): the trace's hit carries the region
    // of the rig it hit, by its key: its tag and text read from the answer, three values
    // wider, 92 bytes, all of it core. (26,702 and 15,616 before both.)
    // r7/predicted (P7, 2026-12-05; 26,749 and 15,663 before): the predicted entry keeps
    // the call's seed and a count of the run's draws in its state block, for `random`
    // there: 28 bytes, all of it core. r8 (2026-12-05): only a mod whose code draws
    // keeps them (rung 12); the grapple draws nothing, so the 28 are gone again.
    assert_eq!(
        (one.component.len(), one.core.len()),
        (26_749, 15_663),
        "the grapple"
    );
    let s1 = sizes(&one.core);
    let get = |s: &[(String, usize)], n: &str| s.iter().find(|(x, _)| x == n).map(|(_, b)| *b);
    eprintln!(
        "one motion: component {} bytes, core {} bytes; Pull.step {:?} B, its entry patina.motion.Pull {:?} B, Motions.pull {:?} B, motion start glue {:?} B, the press handler {:?} B",
        one.component.len(),
        one.core.len(),
        get(&s1, "Pull.step"),
        get(&s1, "patina.motion.Pull"),
        get(&s1, "Motions.pull"),
        get(&s1, patina_manifold::motion::MOTION_START),
        get(&s1, "Grapple.press@game:grapple"),
    );
    // A second motion: the same shape under another name, and a shortcut for it.
    let pull = read("crates/patina-db/tests/fixtures/pull.pta");
    let second = pull.clone()
        + "\npub struct Glide: Motion {\n    toward: Vec3\n    speed: speed\n\n    fn step(body: Body, input: StepInput) -> Step {\n        let to = toward - body.position\n        if to.length <= speed * input.dt {\n            return .keep(to / input.dt)\n        }\n        return .keep(to.normal * speed)\n    }\n}\n\nextend Motions {\n    pub fn glide(toward: Vec3, speed: speed, until: Until) {\n        start(Glide(toward, speed), until: until)\n    }\n}\n";
    let mut d = db(&backend, &grapple());
    d.set_file("scripts/pull.pta", second);
    let b = d.build("game", &Default::default());
    // The second `extend Motions` is refused as a duplicate holder name: give its
    // shortcut in the first block instead.
    let two = match b.linked {
        Some(l) => l,
        None => {
            let merged = pull.replace(
                "extend Motions {\n",
                "pub struct Glide: Motion {\n    toward: Vec3\n    speed: speed\n\n    fn step(body: Body, input: StepInput) -> Step {\n        let to = toward - body.position\n        if to.length <= speed * input.dt {\n            return .keep(to / input.dt)\n        }\n        return .keep(to.normal * speed)\n    }\n}\n\nextend Motions {\n    pub fn glide(toward: Vec3, speed: speed, until: Until) {\n        start(Glide(toward, speed), until: until)\n    }\n\n",
            );
            let mut d = db(&backend, &grapple());
            d.set_file("scripts/pull.pta", merged);
            let b = d.build("game", &Default::default());
            b.linked
                .unwrap_or_else(|| panic!("two motions link: {:?}", b.diagnostics))
        }
    };
    let s2 = sizes(&two.core);
    eprintln!(
        "two motions: component {} bytes (+{}), core {} bytes (+{}); Glide.step {:?} B, patina.motion.Glide {:?} B, Motions.glide {:?} B",
        two.component.len(),
        two.component.len() as i64 - one.component.len() as i64,
        two.core.len(),
        two.core.len() as i64 - one.core.len() as i64,
        get(&s2, "Glide.step"),
        get(&s2, "patina.motion.Glide"),
        get(&s2, "Motions.glide"),
    );
    assert!(get(&s2, "patina.motion.Glide").is_some());
}
