//! The language server over an in-memory mod: [`MemMods`] checks the editor's
//! buffers with the real database against a host's backend, so hover,
//! definition, completion and rename see a real analysis of whatever text they get.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use patina_backend::HostBackend;
use patina_db::Db;
use patina_lsp::{Checked, Mods, Server};
use patina_sema::Assets;
use serde_json::{Value, json};

use crate::rng::Rng;

/// The folder the mod is in, as the editor names it.
pub const ROOT: &str = "/m";

/// A mod at [`ROOT`] whose scripts are the editor's buffers.
pub struct MemMods {
    db: Db,
    buffers: BTreeMap<PathBuf, String>,
}

impl MemMods {
    pub fn new(backend: &Arc<dyn HostBackend>, assets: &Assets) -> MemMods {
        let mut db = Db::new(backend.clone());
        db.set_assets(assets.clone());
        MemMods {
            db,
            buffers: BTreeMap::new(),
        }
    }
}

fn rel(root: &Path, file: &Path) -> Option<String> {
    Some(
        file.strip_prefix(root)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/"),
    )
}

impl Mods for MemMods {
    fn mod_of(&mut self, file: &Path) -> Option<PathBuf> {
        file.starts_with(ROOT).then(|| PathBuf::from(ROOT))
    }

    fn set_buffer(&mut self, file: &Path, text: Option<String>) {
        match text {
            Some(t) => {
                self.buffers.insert(file.to_path_buf(), t);
            }
            None => {
                self.buffers.remove(file);
            }
        }
    }

    fn check(&mut self, root: &Path, full: bool) -> Result<Checked, String> {
        for (path, text) in &self.buffers {
            if let Some(r) = rel(root, path).filter(|r| r.ends_with(".pta")) {
                self.db.set_file(&r, text.clone());
            }
        }
        self.db.set_keep_analysis(true);
        let front = self.db.check(crate::stages::MOD, &Default::default());
        let analysis = self.db.analysis();
        let diagnostics = if full {
            self.db
                .build(crate::stages::MOD, &Default::default())
                .diagnostics
        } else {
            front.diagnostics
        };
        Ok(Checked {
            diagnostics,
            analysis,
            notes: Vec::new(),
            took: Duration::ZERO,
        })
    }

    fn text(&mut self, file: &Path) -> Option<String> {
        self.buffers.get(file).cloned()
    }
}

/// The document a session edits.
pub const URI: &str = "file:///m/scripts/a.pta";

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn notify(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "method": method, "params": params})
}

/// A position somewhere in `text`, or just past it: a real line most of the time,
/// any column (past the line's end, inside a surrogate pair).
fn position(rng: &mut Rng, text: &str) -> Value {
    let lines: Vec<&str> = text.split('\n').collect();
    let line = if rng.chance(1, 10) {
        rng.below(lines.len() as u64 + 5)
    } else {
        rng.below(lines.len() as u64)
    };
    let width = lines
        .get(line as usize)
        .map_or(4, |l| l.encode_utf16().count() as u64);
    let character = if rng.chance(1, 10) {
        rng.below(width + 10)
    } else {
        rng.below(width + 1)
    };
    json!({"line": line, "character": character})
}

/// One random request about [`URI`].
fn random_request(rng: &mut Rng, id: u64, text: &str) -> Value {
    let doc = json!({"uri": URI});
    let at = position(rng, text);
    match rng.below(9) {
        0 | 1 => request(
            id,
            "textDocument/hover",
            json!({"textDocument": doc, "position": at}),
        ),
        2 => request(
            id,
            "textDocument/definition",
            json!({"textDocument": doc, "position": at}),
        ),
        3 | 4 => request(
            id,
            "textDocument/completion",
            json!({"textDocument": doc, "position": at}),
        ),
        5 => request(
            id,
            "textDocument/signatureHelp",
            json!({"textDocument": doc, "position": at}),
        ),
        6 => request(
            id,
            "textDocument/prepareRename",
            json!({"textDocument": doc, "position": at}),
        ),
        7 => {
            let names = [
                "Renamed",
                "x2",
                "",
                "has space",
                "component",
                "é",
                "a.b",
                "Hinge",
            ];
            request(
                id,
                "textDocument/rename",
                json!({"textDocument": doc, "position": at, "newName": rng.pick(&names)}),
            )
        }
        _ => {
            if rng.chance(1, 2) {
                let end = position(rng, text);
                request(
                    id,
                    "textDocument/codeAction",
                    json!({"textDocument": doc, "range": {"start": at, "end": end}, "context": {"diagnostics": []}}),
                )
            } else {
                request(
                    id,
                    "textDocument/formatting",
                    json!({"textDocument": doc, "options": {"tabSize": 4, "insertSpaces": true}}),
                )
            }
        }
    }
}

/// An incremental edit of `text`: a range (sometimes past the end, sometimes
/// backwards) replaced with a word of the corpus or a piece of punctuation. The
/// server applies it to its copy; ours follows only when the range is plain, so the
/// requests after it aim mostly at real places.
fn random_change(rng: &mut Rng, version: i64, text: &str, vocab: &[String]) -> Value {
    let start = position(rng, text);
    let end = if rng.chance(1, 4) {
        position(rng, text)
    } else {
        start.clone()
    };
    let words = ["\n", "{", "}", "(", ".", " ", "\"", "😀"];
    let new = if rng.chance(1, 2) {
        rng.pick(vocab).clone()
    } else {
        rng.pick(&words).to_string()
    };
    notify(
        "textDocument/didChange",
        json!({"textDocument": {"uri": URI, "version": version},
               "contentChanges": [{"range": {"start": start, "end": end}, "text": new}]}),
    )
}

/// A session with the server: initialize, open `text` as [`URI`] (beside the other
/// files `others`, each `scripts/<name>`), then rounds of random requests and edits,
/// whose edits insert `words`.
/// Every answer that says the server tripped over a bug (an internal error) is the
/// failure; a panic the server swallows is caught by the runner.
pub fn session(
    backend: &Arc<dyn HostBackend>,
    assets: &Assets,
    text: &str,
    others: &[(String, String)],
    words: &[String],
    seed: u64,
) -> Result<(), String> {
    let mut rng = Rng::new(seed);
    let vocab = words;
    let mut s = Server::new(Box::new(MemMods::new(backend, assets)));
    let mut out = s.handle(vec![request(
        0,
        "initialize",
        json!({"capabilities": {}, "rootUri": "file:///m"}),
    )]);
    out.extend(s.handle(vec![notify("initialized", json!({}))]));
    let mut opens = vec![notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": URI, "languageId": "patina", "version": 1, "text": text}}),
    )];
    for (name, t) in others {
        opens.push(notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": format!("file:///m/scripts/{name}"), "languageId": "patina", "version": 1, "text": t}}),
        ));
    }
    out.extend(s.handle(opens));
    let mut id = 1;
    let mut version = 1;
    for _ in 0..1 + rng.below(3) {
        let mut batch = Vec::new();
        for _ in 0..1 + rng.below(6) {
            if rng.chance(1, 4) {
                version += 1;
                batch.push(random_change(&mut rng, version, text, vocab));
            } else {
                id += 1;
                batch.push(random_request(&mut rng, id, text));
            }
        }
        out.extend(s.handle(batch));
        if s.has_idle_work() {
            out.extend(s.idle());
        }
    }
    out.extend(s.handle(vec![request(id + 1, "shutdown", Value::Null)]));
    for v in &out {
        if v["error"]["code"] == patina_lsp::rpc::code::INTERNAL_ERROR {
            return Err(format!("lsp: an internal error: {}", v["error"]["message"]));
        }
        // A check that panicked is said in the log, not as an answer.
        if v["method"] == "window/logMessage"
            && v["params"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("a compiler bug"))
        {
            return Err(format!("lsp: a check stopped: {}", v["params"]["message"]));
        }
    }
    Ok(())
}
