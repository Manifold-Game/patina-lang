//! Each stage under test, as a function of a file's text that says what went wrong,
//! if anything did. A panic is caught by the [`crate::runner`]; these return the
//! properties a stage breaks without panicking.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use patina_backend::HostBackend;
use patina_db::Db;
// bridge(stage 8): the fuzz corpus is Manifold mods, read as Manifold lays out
// their data, against Manifold's backend. At the cut its seeds are the toy's
// (`conformance/core`) and its backend the toy's; Manifold keeps a corpus of its own.
use patina_manifold::Backend;
use patina_sema::Assets;

/// The lossless lexer gives back every byte: its tokens, end to end, are the text.
pub fn lex(text: &str) -> Result<(), String> {
    let toks = patina_syntax::lex::lex(text);
    let mut at = 0u32;
    for t in &toks {
        if t.range.start != at {
            return Err(format!(
                "lex: token {:?} starts at {:?}, not where the last ended ({at})",
                t.text, t.range
            ));
        }
        at += t.text.len() as u32;
    }
    let back: String = toks.iter().map(|t| t.text.as_str()).collect();
    if back != text {
        return Err("lex: the tokens are not the text".into());
    }
    Ok(())
}

/// The tree parser keeps every byte (the tree's text is the file's), and the
/// expression parser takes any text.
pub fn parse(text: &str) -> Result<(), String> {
    let p = patina_syntax::parse_file(text);
    if p.tree.text() != text {
        return Err("parse: the tree's text is not the file's".into());
    }
    let _ = patina_syntax::parse_expr(text);
    Ok(())
}

/// The formatter (`patina fmt`, the language server's formatting) on a file that
/// parses: it never refuses (a refusal is the formatter's own bug), and what it
/// gives is formatted already.
pub fn format(text: &str) -> Result<(), String> {
    use patina_syntax::format::{FormatError, format};
    match format(text) {
        Ok(out) => match format(&out) {
            Ok(again) if again == out => Ok(()),
            Ok(_) => Err("format: formatting twice changes the file again".into()),
            Err(e) => Err(format!("format: its own output is not formatted: {e}")),
        },
        Err(FormatError::Syntax { .. }) => Ok(()),
        Err(e @ FormatError::Refused { .. }) => Err(format!("format: refused: {e}")),
    }
}

/// The front end the engine-free stages check with (`patina_interp::front`):
/// Manifold's prelude with no host's fail codes (`Fail`'s one case `other`).
// bridge(stage 8): the toy host's prelude (`patina_toy::ToyHost::front`) replaces
// Manifold's when the corpus does: today's seeds write Manifold's words.
pub fn front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}

/// The checker and lowering, with no engine (`patina_interp::front`: the parser,
/// the items, the checker, the wait rule and the lowering of every body).
pub fn check(text: &str) -> Result<(), String> {
    let _ = front().check(text);
    Ok(())
}

// ---- the engine's host bundle ---------------------------------------------------

/// The engine checkout: `PATINA_MANIFOLD_ENGINE`, else the one linked at `engine/`.
/// With neither a test that needs it fails; `PATINA_SKIP_ENGINE_TESTS=1` skips it,
/// and says so (the rule of every engine test of this repository).
pub fn engine() -> Option<PathBuf> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::root().join("engine"));
    if engine.join("crates/manifold-wit/wit/host.json").exists() {
        return Some(engine);
    }
    if std::env::var_os("PATINA_SKIP_ENGINE_TESTS").is_some_and(|v| v == "1") {
        eprintln!("PATINA_SKIP_ENGINE_TESTS=1: skipped, nothing checked");
        return None;
    }
    panic!(
        "no engine: set PATINA_MANIFOLD_ENGINE to a Manifold checkout (or link one at engine/); \
         PATINA_SKIP_ENGINE_TESTS=1 skips the tests that need it"
    );
}

/// The engine's backend and the corpus's catalog (its assets and the engine's
/// blocks, as the conformance ladder builds with), read once.
pub fn backend() -> Option<(Arc<dyn HostBackend>, Assets)> {
    static ONCE: OnceLock<Option<(Arc<dyn HostBackend>, Assets)>> = OnceLock::new();
    ONCE.get_or_init(|| {
        let engine = engine()?;
        let bundle =
            patina_host::HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
        let backend: Arc<dyn HostBackend> = Arc::new(Backend::new(bundle).expect("the backend"));
        let text = std::fs::read_to_string(crate::root().join("examples/assets.txt"))
            .expect("examples/assets.txt");
        let mut assets = Assets::parse(&text);
        patina_manifold::assets::add_model_sockets(
            &mut assets,
            "assets/base/models/player/default.model.ron",
            "(sockets: { \"hand_r\": (node: \"rightItem\") })",
        );
        let content = patina_host::read_engine_content(&engine).expect("the engine's content list");
        patina_manifold::assets::add_engine(&mut assets, &content);
        patina_manifold::assets::finish(&mut assets);
        Some((backend, assets))
    })
    .clone()
}

/// The mod id the fuzzed mods have.
pub const MOD: &str = "game";

/// A whole build against the engine's host bundle: the database's every stage, the
/// Manifold backend's glue, the wasm and the link. `files` are paths under
/// `scripts/` and their text.
pub fn build(
    backend: &Arc<dyn HostBackend>,
    assets: &Assets,
    files: &[(String, String)],
) -> Result<(), String> {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets.clone());
    for (path, text) in files {
        db.set_file(&format!("scripts/{path}"), text.clone());
    }
    let built = db.build(MOD, &Default::default());
    if !built.has_errors() && built.linked.is_none() {
        return Err("build: no error, and nothing linked".into());
    }
    // The editor's check of the same files, as the language server asks it.
    db.set_keep_analysis(true);
    let _ = db.check(MOD, &Default::default());
    Ok(())
}
