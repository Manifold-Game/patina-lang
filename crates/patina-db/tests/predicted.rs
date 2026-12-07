//! Rung 6, predicted halves, against Manifold's real host bundle: the frost staff
//! (`examples/scripts/12-frost-staff`) checks and links into one module whose
//! predicted handler is a function the engine calls on both machines, with its
//! `server { }` block between `server-begin` and `server-end` and its effects'
//! places in the debug section; its two designed mistakes give their diagnostics;
//! predicted code that does what only the server may is refused at the line, with
//! a fix that wraps it in `server { }` where one helps; optionals of plain values;
//! and a handler that waits. Without an engine it fails
//! (`review_driver_support/engine.rs`).

use patina_manifold::ManifoldLinked;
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

/// The corpus's catalog: the examples' assets, actions and player components.
fn assets() -> Assets {
    let mut a = Assets::parse(&read("examples/assets.txt"));
    patina_manifold::assets::finish(&mut a);
    a
}

/// A mod of the frost staff's folder: `staff` as its script, beside the compiler's
/// cooldown and effects fixtures (components of its own mod; the example builds on
/// base-logic's and base-vitals', across mods).
fn db(backend: &Arc<Backend>, staff: &str) -> Db {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/frost_staff.pta", staff.to_string());
    db.set_file(
        "scripts/cooldown.pta",
        read("crates/patina-db/tests/fixtures/cooldown.pta"),
    );
    db.set_file(
        "scripts/effects.pta",
        read("crates/patina-db/tests/fixtures/effects.pta"),
    );
    db
}

fn predicted_staff() -> String {
    read("examples/scripts/12-frost-staff/frost_staff_predicted.pta")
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

/// `text` with diagnostic `d`'s first fix applied.
fn fixed(text: &str, d: &Diagnostic) -> String {
    let mut out = text.to_string();
    for e in d.fixes[0].edits.iter().rev() {
        out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
    }
    out
}

#[test]
fn the_predicted_staff_links_into_one_module_for_both_machines() {
    let Some(backend) = backend() else { return };
    let mut db = db(&backend, &predicted_staff());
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
    // One handler, two machines: the entry the engine calls with the press, the
    // handler it runs, and the server block's bracket.
    assert!(has("patina.predicted.FrostStaff.press@game:cast"));
    assert!(has("FrostStaff.press@game:cast"));
    assert!(
        has(patina_manifold::predicted::SERVER_BEGIN)
            && has(patina_manifold::predicted::SERVER_END)
    );
    assert!(has(patina_manifold::predicted::TRACE));
    assert!(
        pir.exports
            .iter()
            .any(|e| e.name.starts_with("manifold:ecs/plugin-calls")),
        "the engine reaches it through plugin-calls"
    );
    // The declarations name the handler, its trigger and its target.
    let decls = String::from_utf8_lossy(&linked.manifold().declarations).to_string();
    assert!(decls.contains("FrostStaff.on press(@game:cast)"), "{decls}");
    assert!(decls.contains("game::FrostStaff.press@game:cast"));
    // Where its code makes the effects both machines compare: the cooldown it
    // starts (through `cooldown.start_for`) and the cue, on their lines.
    let src = predicted_staff();
    let line = |needle: &str| src.lines().position(|l| l.contains(needle)).unwrap() as u32 + 1;
    let core = wasmparser::Parser::new(0)
        .parse_all(&linked.core)
        .find_map(|p| match p {
            Ok(wasmparser::Payload::CustomSection(c)) if c.name() == "manifold.debug" => {
                Some(c.data().to_vec())
            }
            _ => None,
        })
        .expect("a debug section");
    let parsed = patina_wasm::debug::parse(&core).unwrap();
    let effects: Vec<(u8, String, u32)> = patina_manifold::effect_records::decode(&parsed.host)
        .unwrap()
        .into_iter()
        .map(|e| {
            assert_eq!(e.handler, "FrostStaff.on press(@game:cast)");
            (e.kind, e.key, e.pos.line)
        })
        .collect();
    assert!(
        effects.contains(&(
            1,
            "game:cooldown".into(),
            line("cooldown.start_for(holder)")
        )),
        "{effects:?}"
    );
    assert!(
        effects.contains(&(5, "base:frost_cast".into(), line("play_cue("))),
        "{effects:?}"
    );
}

/// The frost staff's designed mistakes (examples/scripts/12-frost-staff/mistakes),
/// in place of the staff: the line, the token and, where the compiler can know
/// them, the words.
#[test]
fn the_frost_staffs_mistakes_give_their_diagnostics() {
    let Some(backend) = backend() else { return };
    // f1: the target might be anything; the help's own words ("things that can be
    // affected") are the base library's, which the compiler can't know: it names
    // the component instead.
    let f1 = read("examples/scripts/12-frost-staff/mistakes/f1.pta");
    let mut d1 = db(&backend, &f1);
    let b = d1.build("game", &Default::default());
    let e = first_error(&b);
    // Line, token, message and fix are the designed ones, read from the mistake's
    // `.expect.json`; the help is the compiler's own, for the reason above.
    let want = expected("f1");
    assert_eq!(
        want.3, "Add `: Entity with Effects` so this only runs for things that can be affected.",
        "the designed help (the base library's words)"
    );
    assert_eq!(
        seen(&d1, e),
        (
            want.0,
            want.1,
            want.2,
            "Add `: Entity with Effects` so this only runs for things that have Effects.".into(),
            want.4,
        )
    );
    // Its fix gives the staff as it should be.
    let mut d = db(&backend, &fixed(&f1, e));
    let b = d.build("game", &Default::default());
    assert!(b.linked.is_some(), "{:?}", b.diagnostics);

    // f2: the second argument without its label, word for word.
    let f2 = read("examples/scripts/12-frost-staff/mistakes/f2.pta");
    let mut d2 = db(&backend, &f2);
    let b = d2.build("game", &Default::default());
    let e = first_error(&b);
    assert_eq!(seen(&d2, e), expected("f2"), "f2, word for word");
    let mut d = db(&backend, &fixed(&f2, e));
    let b = d.build("game", &Default::default());
    assert!(b.linked.is_some(), "{:?}", b.diagnostics);
}

/// A designed mistake's expected first error, from its `.expect.json`: line, token,
/// message, help and fix.
fn expected(name: &str) -> (u32, String, String, String, String) {
    let text = read(&format!(
        "examples/scripts/12-frost-staff/mistakes/{name}.expect.json"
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

/// The staff with `from` replaced by `to` (once).
fn staff_with(from: &str, to: &str) -> String {
    let s = predicted_staff();
    assert!(s.contains(from), "{from}");
    s.replacen(from, to, 1)
}

/// Predicted code is refused at the line when it does what only the server may,
/// with a fix that wraps the line in `server { }` where that is the answer.
#[test]
fn predicted_code_that_only_the_server_may_run_is_refused() {
    let Some(backend) = backend() else { return };
    type Case = (
        &'static str,
        &'static str,
        (u32, &'static str, &'static str, &'static str, &'static str),
        bool,
    );
    let cases: Vec<Case> = vec![
        (
            "        cooldown.start_for(holder)\n",
            "        cooldown.start_for(holder)\n        world.tell(\"Cast!\")\n",
            (
                14,
                "tell",
                "`tell` only happens on the server, and this handler is `predicted`: it also runs on the player's machine.",
                "Wrap it in `server { }`, so the player's machine skips it and the server does it once.",
                "Wrap in server { }",
            ),
            true,
        ),
        (
            "    let range = 20m\n",
            "    let range = 20m\n    var casts = 0\n",
            (
                15,
                "casts",
                "predicted code can't change `casts`: it's a plain `var`, which only the server has",
                "Change it inside `server { }`, which runs only on the server.",
                "Wrap in server { }",
            ),
            true,
        ),
        (
            "    let range = 20m\n",
            "    let range = 20m\n    var charge = 3\n",
            (
                13,
                "charge",
                "`charge` is a plain `var`, which only the server has, so predicted code can't read it",
                "Make it `sync var` so the player's machine has it too, or read it inside `server { }`.",
                "",
            ),
            false,
        ),
        (
            "        server {\n",
            "        if let t: Entity with Effects = hit.entity { t.Effects.apply(slow, for: 5s) }\n        server {\n",
            // Whether the entity it hit has Effects is itself the server's to know,
            // so the whole `if let` goes in the block (review P12b).
            (
                15,
                "hit.entity",
                "whether another entity has Effects is known only on the server, so in predicted code this `if let` goes in `server { }`",
                "The player's machine has its own body's components; anyone else's are the server's to read.",
                "Wrap in server { }",
            ),
            true,
        ),
        (
            "                holder.Effects.apply(haste, for: 3s)\n",
            "                holder.Effects.apply(haste, for: 3s)\n                casts += 1\n",
            (
                20,
                "casts",
                "`casts` is synced, and the player's machine skips `server { }`, so the two machines would disagree about it",
                "Change it outside `server { }`, where both machines run the same code.",
                "",
            ),
            false,
        ),
        (
            "        cooldown.start_for(holder)\n",
            "        cooldown.start_for(holder)\n        wait 1s\n",
            (
                14,
                "wait",
                "`predicted` code can't `wait`.",
                "If the server disagrees, the player's machine must undo it at once. For something over time, use an engine motion or a timer.",
                "Remove the wait",
            ),
            false,
        ),
    ];
    let mut codes = Vec::new();
    for (from, to, want, fix_builds) in cases {
        let mut text = staff_with(from, to);
        // The plain-var cases need the var used.
        if to.contains("var casts") {
            text = text.replace(
                "        cooldown.start_for(holder)\n",
                "        cooldown.start_for(holder)\n        casts += 1\n",
            );
        }
        if to.contains("var charge") {
            text = text.replace(
                "        if !cooldown.ready_for(holder) { return }\n",
                "        if !cooldown.ready_for(holder) { return }\n        if charge == 0 { return }\n",
            );
        }
        if to.contains("casts += 1\n") && !to.contains("var casts") {
            text = text.replace(
                "    let range = 20m\n",
                "    sync var casts = 0\n    let range = 20m\n",
            );
        }
        let mut d = db(&backend, &text);
        let b = d.build("game", &Default::default());
        let e = first_error(&b);
        let got = seen(&d, e);
        assert_eq!(
            (
                got.0,
                got.1.as_str(),
                got.2.as_str(),
                got.3.as_str(),
                got.4.as_str()
            ),
            want,
            "at the line, word for word:\n{text}"
        );
        codes.push(e.code);
        if fix_builds {
            let mut d = db(&backend, &fixed(&text, e));
            let b = d.build("game", &Default::default());
            assert!(b.linked.is_some(), "the fix builds: {:?}", b.diagnostics);
        }
    }
    // Each case's code, in the table's order.
    assert_eq!(
        codes,
        ["P0835", "P0833", "P0832", "P0845", "P0834", "P0838"]
    );
}

/// A function predicted code calls is checked the same way: the call is refused,
/// naming what the function does and its line.
#[test]
fn a_function_predicted_code_calls_is_checked_too() {
    let Some(backend) = backend() else { return };
    let cooldown = read("crates/patina-db/tests/fixtures/cooldown.pta").replace(
        "    pub fn start_for(user: Entity) {\n",
        "    var starts = 0\n\n    pub fn start_for(user: Entity) {\n        starts += 1\n",
    );
    let mut d = db(&backend, &predicted_staff());
    d.set_file("scripts/cooldown.pta", cooldown.clone());
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    let line = cooldown
        .lines()
        .position(|l| l.contains("starts += 1"))
        .unwrap()
        + 1;
    let got = seen(&d, e);
    assert_eq!(got.1, "cooldown.start_for(holder)");
    assert_eq!(
        got.2,
        format!(
            "`start_for` can't run in predicted code: it changes `starts`, a plain var (scripts/cooldown.pta line {line})"
        )
    );
    assert_eq!(got.4, "Wrap in server { }");
}

#[test]
fn predicted_and_server_belong_together() {
    let Some(backend) = backend() else { return };
    let staff = predicted_staff();
    // `server { }` outside predicted code.
    let mut d = db(&backend, &staff.replace("predicted on press", "on press"));
    let b = d.build("game", &Default::default());
    // A press without `predicted` is server code (rung 8), where a `server { }`
    // block says nothing, and so each of the staff's is said.
    let said: Vec<&str> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.message.as_str())
        .collect();
    assert!(
        said.contains(
            &"`server { }` belongs in a predicted handler: everything else already runs only on the server"
        ),
        "{said:?}"
    );
    // `predicted` on an event the player's machine can't predict.
    let mut d = db(
        &backend,
        &staff.replace(
            "    predicted on press(@game:cast) {",
            "    predicted on use(user: Entity) {",
        ),
    );
    let b = d.build("game", &Default::default());
    let e = first_error(&b);
    let got = seen(&d, e);
    assert_eq!(
        (got.1.as_str(), got.2.as_str(), got.4.as_str()),
        (
            "predicted",
            "`use` can't be predicted: only `on press`, `on release` and `on entity.motion.ended` run on the player's machine",
            "Remove predicted",
        )
    );
}

/// Optionals of plain values: `int?` and `time?` carry whether they are there, and
/// read with `if let`, `??` and `?? return`.
#[test]
fn optionals_of_plain_values() {
    let Some(backend) = backend() else { return };
    let src = r#"
component Counter {
    sync var clicks = 0

    fn bonus(n: int) -> int? {
        if n > 2 { return n * 2 }
        return none
    }

    fn delay(n: int) -> time? {
        if n > 0 { return 1s }
        return none
    }

    on use(player: Player) {
        clicks += bonus(clicks) ?? 1
        if let d = delay(clicks) {
            if d > 0s { clicks += 1 }
        }
        let b = bonus(clicks) ?? return
        clicks += b
    }
}
"#;
    let mut d = Db::new(backend.clone());
    d.set_file("scripts/counter.pta", src.to_string());
    let b = d.build("opt", &Default::default());
    assert!(b.linked.is_some(), "{:?}", b.diagnostics);
    // `bonus` gives whether it has a value, then the value.
    let f = b
        .linked
        .as_ref()
        .unwrap()
        .pir
        .functions
        .iter()
        .find(|f| f.name == "Counter.bonus")
        .unwrap();
    assert_eq!(
        f.results,
        vec![patina_ir::ValTy::I32, patina_ir::ValTy::I64]
    );
    // A plain value where an optional is wanted is "there"; an optional where a
    // plain value is wanted is a mistake.
    let mut d = Db::new(backend.clone());
    d.set_file(
        "scripts/counter.pta",
        src.replace("clicks += bonus(clicks) ?? 1", "clicks += bonus(clicks)"),
    );
    let b = d.build("opt", &Default::default());
    assert!(b.has_errors());
}

/// A handler whose code waits runs as a task its event starts.
#[test]
fn a_handler_can_wait() {
    let Some(backend) = backend() else { return };
    let src = r#"
component Bell {
    sync var rings = 0

    on use(player: Player) {
        rings += 1
        wait 2s
        rings += 1
        player.tell("Rung twice")
    }
}
"#;
    let mut d = Db::new(backend.clone());
    d.set_file("scripts/bell.pta", src.to_string());
    let b = d.build("bell", &Default::default());
    assert!(b.linked.is_some(), "{:?}", b.diagnostics);
    let linked = b.linked.unwrap();
    let has = |name: &str| linked.pir.functions.iter().any(|f| f.name == name);
    // The handler starts its body, which waits as any function does.
    assert!(has("Bell.use") && has("Bell.use#wait"));
    assert!(has("patina.sys.tasks"), "the task system resumes it");
}
