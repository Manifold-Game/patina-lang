//! Each stage under test, as a function of a file's text that says what went wrong,
//! if anything did. A panic is caught by the [`crate::runner`]; these return the
//! properties a stage breaks without panicking.

use std::sync::Arc;

use patina_backend::HostBackend;
use patina_db::Db;
use patina_sema::Assets;
use patina_toy::ToyHost;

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

/// The front end the backend-free stages check with (`patina_interp::front`): the
/// toy host's prelude and profile, with no rules of a host's own, and none of what its
/// link can't carry refused ([`patina_sema::limits`]): these stages have no link.
pub fn front() -> patina_interp::front::Front {
    ToyHost
        .front()
        .with_limits(patina_sema::limits::Limits::default())
}

/// The checker and lowering, with no backend (`patina_interp::front`: the parser,
/// the items, the checker, the wait rule and the lowering of every body).
pub fn check(text: &str) -> Result<(), String> {
    let _ = front().check(text);
    Ok(())
}

// ---- a host's backend --------------------------------------------------------

/// The toy host's backend and its catalog (none): what a whole build and the language
/// server are fuzzed against in the core. A host fuzzes its own backend with the same
/// stages ([`build`], [`crate::lsp::session`]).
pub fn backend() -> (Arc<dyn HostBackend>, Assets) {
    (ToyHost.backend(), Assets::default())
}

/// The net host's backend (`hosts/net`), the second test host: what the never-crash
/// tests also build against, so the words and the lacks the toy doesn't have are
/// fuzzed too.
pub fn net_backend() -> (Arc<dyn HostBackend>, Assets) {
    (patina_net::NetHost.backend(), Assets::default())
}

/// The mod id the fuzzed mods have.
pub const MOD: &str = "game";

/// A whole build against `backend`: the database's every stage, the backend's
/// glue, the wasm and the link. `files` are paths under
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
