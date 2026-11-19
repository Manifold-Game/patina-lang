//! The server's state and its dispatch: one batch of messages in, the messages to
//! send out. Nothing here reads a file or a stream, so tests can drive it directly;
//! [`crate::serve`] puts it on stdio.
//!
//! - Documents are kept by URI, with their version and text; edits are applied as
//!   they come and handed to [`Mods::set_buffer`].
//! - A mod's check is owed after an edit (the front end) or an open or save (the full
//!   check, as `patina check`), and paid once per batch, or before a request about
//!   one of its files, so a request never answers from text older than the editor's.
//! - After an edit's front-end check, the full check follows when nothing newer is
//!   waiting ([`Server::idle`]): its diagnostics (the reload check's among them, O5
//!   "the studio warns on the edit") replace the front end's.
//! - Diagnostics are published per file the check names; a file that had some and
//!   has none now is sent an empty list.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use patina_db::Analysis;
use patina_sema::Diagnostic;
use serde_json::{Value, json};

use crate::rpc::{self, Message, code};
use crate::text::{Encoding, Lines, apply_change};
use crate::{Checked, Mods, convert, nav};

/// One open document.
struct Doc {
    path: Option<PathBuf>,
    version: i64,
    text: String,
    /// The folder of its mod, when it is in one.
    root: Option<PathBuf>,
}

/// The check a mod is owed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Owed {
    Front,
    Full,
}

/// One mod the editor has files of.
#[derive(Default)]
struct ModState {
    /// The check owed, if any: its diagnostics are published.
    owed: Option<Owed>,
    /// What the last front-end check knew.
    analysis: Option<Arc<Analysis>>,
    /// An edit came after [`Self::analysis`].
    stale: bool,
    /// The last check's diagnostics, by their file.
    diagnostics: BTreeMap<PathBuf, Vec<Diagnostic>>,
    /// A check has answered since the mod was last refused: [`Self::diagnostics`]
    /// is what the files on disk give.
    checked: bool,
    /// The last check was the front end's: the full check follows when the editor
    /// is idle.
    trailing: bool,
    /// Why the mod can't be checked, once said.
    refused: Option<String>,
}

/// How long checks took, for the costs test (`patina/lsp-costs`).
#[derive(Clone, Debug, Default)]
pub struct Timings {
    /// Each check: whether it was full, and how long it took.
    pub checks: Vec<(bool, Duration)>,
}

pub struct Server {
    mods: Box<dyn Mods>,
    docs: BTreeMap<String, Doc>,
    roots: BTreeMap<PathBuf, ModState>,
    enc: Encoding,
    initialized: bool,
    shutdown: bool,
    exited: bool,
    /// Documents in no mod whose syntax errors are owed.
    loose: BTreeSet<String>,
    /// The client registers file watchers when asked (`workspace.didChangeWatchedFiles`).
    can_watch: bool,
    /// The id of the next request the server sends.
    next_id: i64,
    pub timings: Timings,
}

impl Server {
    pub fn new(mods: Box<dyn Mods>) -> Self {
        Server {
            mods,
            docs: BTreeMap::new(),
            roots: BTreeMap::new(),
            enc: Encoding::Utf16,
            initialized: false,
            shutdown: false,
            exited: false,
            loose: BTreeSet::new(),
            can_watch: false,
            next_id: 0,
            timings: Timings::default(),
        }
    }

    pub fn exited(&self) -> bool {
        self.exited
    }

    pub fn exit_code(&self) -> i32 {
        if self.shutdown { 0 } else { 1 }
    }

    /// Handle one batch: everything the client sent while the last batch was being
    /// worked. Requests are answered in order; checks owed are paid before a request
    /// that needs them and at the end.
    pub fn handle(&mut self, batch: Vec<Value>) -> Vec<Value> {
        let mut out = Vec::new();
        let mut messages = Vec::with_capacity(batch.len());
        for v in batch {
            match Message::from_json(v) {
                Ok(m) => messages.push(m),
                Err(why) => out.push(rpc::error(&Value::Null, code::INVALID_REQUEST, &why)),
            }
        }
        // A cancel for a request in this batch: it is answered unworked.
        let cancelled: BTreeSet<String> = messages
            .iter()
            .filter_map(|m| match m {
                Message::Notification { method, params } if method == "$/cancelRequest" => {
                    params.get("id").map(Value::to_string)
                }
                _ => None,
            })
            .collect();
        for m in messages {
            if self.exited {
                break;
            }
            match m {
                Message::Request { id, method, params } => {
                    if cancelled.contains(&id.to_string()) {
                        out.push(rpc::error(&id, code::REQUEST_CANCELLED, "cancelled"));
                        continue;
                    }
                    let answer = self.request(&method, &params, &mut out);
                    out.push(match answer {
                        Ok(result) => rpc::response(&id, result),
                        Err((code, why)) => rpc::error(&id, code, &why),
                    });
                }
                Message::Notification { method, params } => {
                    self.notification(&method, &params, &mut out);
                }
                Message::Response { .. } => {}
            }
        }
        if !self.exited {
            self.pay_all(&mut out);
        }
        out
    }

    /// Whether a full check waits for the editor to be idle ([`Server::idle`]).
    pub fn has_idle_work(&self) -> bool {
        self.roots.values().any(|m| m.trailing && m.owed.is_none())
    }

    /// The full checks that follow front-end ones, run when no message is waiting:
    /// what they publish.
    pub fn idle(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        let roots: Vec<PathBuf> = self
            .roots
            .iter()
            .filter(|(_, m)| m.trailing && m.owed.is_none())
            .map(|(r, _)| r.clone())
            .collect();
        for root in roots {
            if let Some(m) = self.roots.get_mut(&root) {
                m.trailing = false;
                m.owed = Some(Owed::Full);
            }
            self.pay(&root, &mut out);
        }
        out
    }

    fn request(
        &mut self,
        method: &str,
        params: &Value,
        out: &mut Vec<Value>,
    ) -> Result<Value, (i64, String)> {
        if method == "initialize" {
            return Ok(self.initialize(params));
        }
        if !self.initialized {
            return Err((code::SERVER_NOT_INITIALIZED, "initialize first".into()));
        }
        if self.shutdown {
            return Err((code::INVALID_REQUEST, "the server is shutting down".into()));
        }
        match method {
            "shutdown" => {
                self.shutdown = true;
                Ok(Value::Null)
            }
            "textDocument/hover" => {
                let (uri, offset) = self.at(params)?;
                Ok(self
                    .with_analysis(&uri, out, |s, a, path, rel| {
                        let text = &s.docs[&uri].text;
                        nav::hover(a, rel, text, offset, &mut |m| s.mods.version_of(path, m))
                            .map(|h| h.json(&Lines::new(text), s.enc))
                    })
                    .unwrap_or(Value::Null))
            }
            "textDocument/definition" => {
                let (uri, offset) = self.at(params)?;
                Ok(self
                    .with_analysis(&uri, out, |s, a, root, rel| {
                        let text = s.docs[&uri].text.clone();
                        let (file, range) = nav::definition(a, rel, &text, offset)?;
                        let target = root.join(&file);
                        let target_text = s.text_of(&target)?;
                        let uri = s.uri_of(&target);
                        Some(json!({
                            "uri": uri,
                            "range": Lines::new(&target_text).range_json(range, s.enc),
                        }))
                    })
                    .unwrap_or(Value::Null))
            }
            "textDocument/codeAction" => {
                let uri = doc_uri(params)?;
                let Some(doc) = self.docs.get(&uri) else {
                    return Ok(json!([]));
                };
                let lines = Lines::new(&doc.text);
                let want = params
                    .get("range")
                    .and_then(|r| lines.range_of(r, self.enc))
                    .ok_or((code::INVALID_PARAMS, "no range".to_string()))?;
                let Some(root) = doc.root.clone() else {
                    return Ok(json!([]));
                };
                self.pay(&root, out);
                Ok(Value::Array(self.code_actions(&root, &uri, want)))
            }
            "textDocument/formatting" => {
                let uri = doc_uri(params)?;
                let Some(doc) = self.docs.get(&uri) else {
                    return Ok(Value::Null);
                };
                match patina_syntax::format::format(&doc.text) {
                    Ok(new) => Ok(convert::whole_edit(&doc.text, &new, self.enc)),
                    // The syntax error is already a diagnostic: nothing to format.
                    Err(patina_syntax::format::FormatError::Syntax { .. }) => Ok(Value::Null),
                    Err(e) => Err((code::INTERNAL_ERROR, e.to_string())),
                }
            }
            _ => Err((code::METHOD_NOT_FOUND, format!("no method `{method}`"))),
        }
    }

    fn initialize(&mut self, params: &Value) -> Value {
        self.initialized = true;
        let offered = params
            .pointer("/capabilities/general/positionEncodings")
            .and_then(Value::as_array);
        self.enc = match offered {
            Some(l) if l.iter().any(|e| e == "utf-8") => Encoding::Utf8,
            _ => Encoding::Utf16,
        };
        self.can_watch = params
            .pointer("/capabilities/workspace/didChangeWatchedFiles/dynamicRegistration")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(options) = params.get("initializationOptions") {
            self.mods.configure(options);
        }
        json!({
            "capabilities": {
                "positionEncoding": self.enc.name(),
                "textDocumentSync": {
                    "openClose": true,
                    "change": 2,
                    "save": { "includeText": false },
                },
                "hoverProvider": true,
                "definitionProvider": true,
                "codeActionProvider": { "codeActionKinds": ["quickfix"] },
                "documentFormattingProvider": true,
            },
            "serverInfo": { "name": "patina", "version": env!("CARGO_PKG_VERSION") },
        })
    }

    fn notification(&mut self, method: &str, params: &Value, out: &mut Vec<Value>) {
        match method {
            "initialized" => {
                // What a check reads besides the open files: scripts, data, `mod.toml`,
                // `assets.txt`. A change outside the editor (the studio's quest map,
                // a checkout) is a save.
                if self.can_watch {
                    self.next_id += 1;
                    out.push(json!({
                        "jsonrpc": "2.0",
                        "id": format!("patina-{}", self.next_id),
                        "method": "client/registerCapability",
                        "params": { "registrations": [{
                            "id": "patina-files",
                            "method": "workspace/didChangeWatchedFiles",
                            "registerOptions": { "watchers": [
                                { "globPattern": "**/*.{pta,ron,toml,txt}" },
                            ] },
                        }] },
                    }));
                }
            }
            "workspace/didChangeWatchedFiles" => {
                let Some(changes) = params.get("changes").and_then(Value::as_array) else {
                    return;
                };
                for c in changes {
                    let Some(uri) = c.get("uri").and_then(Value::as_str) else {
                        continue;
                    };
                    // An open file is the editor's: its buffer is what counts.
                    if self.docs.contains_key(uri) {
                        continue;
                    }
                    let root = convert::uri_to_path(uri).and_then(|p| self.mods.mod_of(&p));
                    if let Some(root) = root
                        && self.roots.contains_key(&root)
                    {
                        self.owe(uri, Some(root), Owed::Full);
                    }
                }
            }
            "$/cancelRequest" | "$/setTrace" => {}
            "exit" => self.exited = true,
            "textDocument/didOpen" => {
                let Some(d) = params.get("textDocument") else {
                    return;
                };
                let (Some(uri), Some(text)) = (
                    d.get("uri").and_then(Value::as_str),
                    d.get("text").and_then(Value::as_str),
                ) else {
                    return;
                };
                let path = convert::uri_to_path(uri);
                let root = path.as_deref().and_then(|p| self.mods.mod_of(p));
                // What the mod's last check read of it, before the buffer hides it.
                let on_disk = path.as_deref().and_then(|p| self.mods.text(p));
                if let Some(p) = &path {
                    self.mods.set_buffer(p, Some(text.to_string()));
                }
                self.docs.insert(
                    uri.to_string(),
                    Doc {
                        path: path.clone(),
                        version: d.get("version").and_then(Value::as_i64).unwrap_or(0),
                        text: text.to_string(),
                        root: root.clone(),
                    },
                );
                // A file opened as the disk has it, in a mod whose check is current,
                // is what that check read: its diagnostics stand, and no check runs
                // (opening files one by one costs nothing). Else the full check.
                let current = root
                    .as_ref()
                    .and_then(|r| self.roots.get(r))
                    .is_some_and(|m| m.checked && m.owed.is_none());
                match (root, path) {
                    (Some(root), Some(path)) if current && on_disk.as_deref() == Some(text) => {
                        self.publish_file(&root, &path, out);
                    }
                    (root, _) => self.owe(uri, root, Owed::Full),
                }
            }
            "textDocument/didChange" => {
                let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
                    return;
                };
                let enc = self.enc;
                let Some(doc) = self.docs.get_mut(uri) else {
                    return;
                };
                if let Some(changes) = params.get("contentChanges").and_then(Value::as_array) {
                    for c in changes {
                        if let Err(why) = apply_change(&mut doc.text, c, enc) {
                            out.push(log(&format!("{uri}: {why}")));
                        }
                    }
                }
                if let Some(v) = params
                    .pointer("/textDocument/version")
                    .and_then(Value::as_i64)
                {
                    doc.version = v;
                }
                if let Some(p) = &doc.path {
                    self.mods.set_buffer(p, Some(doc.text.clone()));
                }
                let root = doc.root.clone();
                self.owe(uri, root, Owed::Front);
            }
            "textDocument/didSave" => {
                let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
                    return;
                };
                let root = self.docs.get(uri).and_then(|d| d.root.clone());
                self.owe(uri, root, Owed::Full);
            }
            "textDocument/didClose" => {
                let Some(uri) = params.pointer("/textDocument/uri").and_then(Value::as_str) else {
                    return;
                };
                let Some(doc) = self.docs.remove(uri) else {
                    return;
                };
                self.loose.remove(uri);
                if let Some(p) = &doc.path {
                    self.mods.set_buffer(p, None);
                }
                match doc.root {
                    // The disk's text again, which may not be the buffer's.
                    Some(root) => self.owe(uri, Some(root), Owed::Front),
                    None => out.push(publish(uri, None, Vec::new())),
                }
            }
            _ => {}
        }
    }

    fn owe(&mut self, uri: &str, root: Option<PathBuf>, owed: Owed) {
        match root {
            Some(root) => {
                let m = self.roots.entry(root).or_default();
                m.owed = m.owed.max(Some(owed));
                m.stale = true;
            }
            None => {
                self.loose.insert(uri.to_string());
            }
        }
    }

    /// Pay every check owed.
    fn pay_all(&mut self, out: &mut Vec<Value>) {
        let roots: Vec<PathBuf> = self
            .roots
            .iter()
            .filter(|(_, m)| m.owed.is_some())
            .map(|(r, _)| r.clone())
            .collect();
        for root in roots {
            self.pay(&root, out);
        }
        for uri in std::mem::take(&mut self.loose) {
            if let Some(doc) = self.docs.get(&uri) {
                let diags = syntax_diagnostics(&doc.text);
                let lines = Lines::new(&doc.text);
                let list = diags
                    .iter()
                    .map(|d| convert::diagnostic(d, &lines, self.enc, &uri, &mut |_| None))
                    .collect();
                out.push(publish(&uri, Some(doc.version), list));
            }
        }
    }

    /// Pay the check `root` is owed, if any, and publish what it says.
    fn pay(&mut self, root: &Path, out: &mut Vec<Value>) {
        let Some(owed) = self.roots.get_mut(root).and_then(|m| m.owed.take()) else {
            return;
        };
        let full = owed == Owed::Full;
        let started = Instant::now();
        let checked = catch(|| self.mods.check(root, full));
        self.timings.checks.push((full, started.elapsed()));
        match checked {
            Ok(Ok(c)) => self.publish_checked(root, c, full, out),
            Ok(Err(why)) => self.refused(root, why, out),
            Err(panic) => {
                out.push(log(&format!(
                    "the check of {} stopped (a compiler bug): {panic}",
                    root.display()
                )));
            }
        }
    }

    /// Run a front-end check for the analysis alone, publishing nothing: after a
    /// full check, before an edit, the full check's diagnostics stand.
    fn refresh(&mut self, root: &Path, out: &mut Vec<Value>) {
        self.pay(root, out);
        let m = self.roots.entry(root.to_path_buf()).or_default();
        if !m.stale && m.analysis.is_some() {
            return;
        }
        let started = Instant::now();
        let checked = catch(|| self.mods.check(root, false));
        self.timings.checks.push((false, started.elapsed()));
        if let Ok(Ok(c)) = checked {
            let m = self.roots.entry(root.to_path_buf()).or_default();
            m.analysis = c.analysis;
            m.stale = false;
        }
    }

    fn publish_checked(&mut self, root: &Path, c: Checked, full: bool, out: &mut Vec<Value>) {
        for n in &c.notes {
            out.push(log(n));
        }
        let mut by_file: BTreeMap<PathBuf, Vec<Diagnostic>> = BTreeMap::new();
        for d in c.diagnostics {
            let file = if d.file.is_empty() {
                root.join("mod.toml")
            } else {
                root.join(&d.file)
            };
            by_file.entry(file).or_default().push(d);
        }
        // A file that had diagnostics and has none now, and every open file of the
        // mod, is told so: an empty list clears what the editor shows.
        let mut files: BTreeSet<PathBuf> = self
            .roots
            .get(root)
            .map(|m| m.diagnostics.keys().cloned().collect())
            .unwrap_or_default();
        files.extend(
            self.docs
                .values()
                .filter(|d| d.root.as_deref() == Some(root))
                .filter_map(|d| d.path.clone()),
        );
        files.extend(by_file.keys().cloned());
        let m = self.roots.entry(root.to_path_buf()).or_default();
        m.diagnostics = by_file;
        m.refused = None;
        m.checked = true;
        m.trailing = !full;
        if !full {
            m.analysis = c.analysis;
            m.stale = false;
        }
        for file in files {
            self.publish_file(root, &file, out);
        }
    }

    /// Publish what the mod's last check said of `file`.
    fn publish_file(&mut self, root: &Path, file: &Path, out: &mut Vec<Value>) {
        let diags = self
            .roots
            .get(root)
            .and_then(|m| m.diagnostics.get(file))
            .cloned()
            .unwrap_or_default();
        let uri = self.uri_of(file);
        let version = self.docs.get(&uri).map(|d| d.version);
        if diags.is_empty() {
            out.push(publish(&uri, version, Vec::new()));
            return;
        }
        let text = self.text_of(file).unwrap_or_default();
        let lines = Lines::new(&text);
        let enc = self.enc;
        let list: Vec<Value> = diags
            .iter()
            .map(|d| convert::diagnostic(d, &lines, enc, &uri, &mut |_| None))
            .collect();
        out.push(publish(&uri, version, list));
    }

    /// The mod can't be checked: say why once, and give its open files their
    /// syntax errors.
    fn refused(&mut self, root: &Path, why: String, out: &mut Vec<Value>) {
        let m = self.roots.entry(root.to_path_buf()).or_default();
        if m.refused.as_deref() != Some(why.as_str()) {
            out.push(rpc::notification(
                "window/showMessage",
                json!({ "type": 2, "message": format!("patina: {} can't be checked: {why}", root.display()) }),
            ));
            m.refused = Some(why);
        }
        m.diagnostics.clear();
        m.analysis = None;
        m.checked = false;
        m.trailing = false;
        let uris: Vec<String> = self
            .docs
            .iter()
            .filter(|(_, d)| d.root.as_deref() == Some(root))
            .map(|(u, _)| u.clone())
            .collect();
        for uri in uris {
            let doc = &self.docs[&uri];
            let lines = Lines::new(&doc.text);
            let list = syntax_diagnostics(&doc.text)
                .iter()
                .map(|d| convert::diagnostic(d, &lines, self.enc, &uri, &mut |_| None))
                .collect();
            out.push(publish(&uri, Some(doc.version), list));
        }
    }

    /// The text of `path`: its open document's, else what the mod's check reads.
    fn text_of(&mut self, path: &Path) -> Option<String> {
        if let Some(d) = self.docs.values().find(|d| d.path.as_deref() == Some(path)) {
            return Some(d.text.clone());
        }
        self.mods.text(path)
    }

    /// The URI of `path`: the one the client opened it by, when it is open (clients
    /// spell URIs differently: `c%3A`, `c:`), else ours.
    fn uri_of(&self, path: &Path) -> String {
        self.docs
            .iter()
            .find(|(_, d)| d.path.as_deref() == Some(path))
            .map_or_else(|| convert::path_to_uri(path), |(u, _)| u.clone())
    }

    /// The document and byte offset a positional request names.
    fn at(&self, params: &Value) -> Result<(String, u32), (i64, String)> {
        let uri = doc_uri(params)?;
        let doc = self
            .docs
            .get(&uri)
            .ok_or((code::INVALID_PARAMS, format!("{uri} is not open")))?;
        let offset = params
            .get("position")
            .and_then(|p| Lines::new(&doc.text).offset_of(p, self.enc))
            .ok_or((code::INVALID_PARAMS, "no position".to_string()))?;
        Ok((uri, offset))
    }

    /// Run `f` with the analysis of `uri`'s mod, fresh for the editor's text, the
    /// mod's folder and the file's path in the mod.
    fn with_analysis<T>(
        &mut self,
        uri: &str,
        out: &mut Vec<Value>,
        f: impl FnOnce(&mut Self, &Analysis, &Path, &str) -> Option<T>,
    ) -> Option<T> {
        let doc = self.docs.get(uri)?;
        let root = doc.root.clone()?;
        let rel = rel_path(&root, doc.path.as_deref()?)?;
        self.refresh(&root, out);
        let analysis = self.roots.get(&root)?.analysis.clone()?;
        catch(|| f(self, &analysis, &root, &rel)).ok().flatten()
    }

    fn code_actions(
        &mut self,
        root: &Path,
        uri: &str,
        want: patina_syntax::TextRange,
    ) -> Vec<Value> {
        let path = self.docs.get(uri).and_then(|d| d.path.clone());
        let Some(diags) = path.and_then(|p| self.roots.get(root)?.diagnostics.get(&p).cloned())
        else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        let text = self
            .docs
            .get(uri)
            .map(|d| d.text.clone())
            .unwrap_or_default();
        let lines = Lines::new(&text);
        for d in diags.iter().filter(|d| !d.fixes.is_empty()) {
            let touches = d.range.start <= want.end && want.start <= d.range.end;
            if !touches {
                continue;
            }
            let enc = self.enc;
            let mut texts: BTreeMap<String, Option<String>> = BTreeMap::new();
            let mut text_for = |file: &str| -> Option<(String, String)> {
                let p = root.join(file);
                let t = texts
                    .entry(file.to_string())
                    .or_insert_with(|| self.text_of(&p));
                t.clone().map(|t| (self.uri_of(&p), t))
            };
            let lsp = convert::diagnostic(d, &lines, enc, uri, &mut text_for);
            for fix in &d.fixes {
                if let Some(edit) = convert::workspace_edit(fix, uri, &text, enc, &mut text_for) {
                    actions.push(json!({
                        "title": fix.title,
                        "kind": "quickfix",
                        "diagnostics": [lsp.clone()],
                        "isPreferred": d.fixes.len() == 1,
                        "edit": edit,
                    }));
                }
            }
        }
        actions
    }
}

fn doc_uri(params: &Value) -> Result<String, (i64, String)> {
    params
        .pointer("/textDocument/uri")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or((code::INVALID_PARAMS, "no textDocument.uri".to_string()))
}

/// `path` relative to `root`, with `/` between its parts, as the mod names files.
fn rel_path(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    Some(
        rel.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

fn publish(uri: &str, version: Option<i64>, diagnostics: Vec<Value>) -> Value {
    let mut params = json!({ "uri": uri, "diagnostics": diagnostics });
    if let Some(v) = version {
        params["version"] = json!(v);
    }
    rpc::notification("textDocument/publishDiagnostics", params)
}

fn log(message: &str) -> Value {
    rpc::notification(
        "window/logMessage",
        json!({ "type": 3, "message": message }),
    )
}

/// A file's syntax errors, for a file no mod holds or a mod that can't be checked.
fn syntax_diagnostics(text: &str) -> Vec<Diagnostic> {
    patina_syntax::parse_file(text)
        .errors
        .iter()
        .map(|e| Diagnostic::error("P0101", e.range, e.message.clone()))
        .collect()
}

/// Run `f`, turning a panic into its message: one check that trips over a compiler
/// bug answers that request with an error, and the server goes on.
fn catch<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| {
        p.downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A mod at `/m` whose check gives each buffer's syntax errors and records
    /// which checks ran.
    #[derive(Default)]
    struct Fake {
        buffers: BTreeMap<PathBuf, String>,
        checks: Rc<RefCell<Vec<bool>>>,
    }

    impl Mods for Fake {
        fn mod_of(&mut self, file: &Path) -> Option<PathBuf> {
            file.starts_with("/m").then(|| PathBuf::from("/m"))
        }
        fn set_buffer(&mut self, file: &Path, text: Option<String>) {
            match text {
                Some(t) => self.buffers.insert(file.to_path_buf(), t),
                None => self.buffers.remove(file),
            };
        }
        fn check(&mut self, _root: &Path, full: bool) -> Result<Checked, String> {
            self.checks.borrow_mut().push(full);
            let mut diagnostics = Vec::new();
            for (p, t) in &self.buffers {
                let rel = p.strip_prefix("/m").unwrap().to_string_lossy().into_owned();
                diagnostics.extend(syntax_diagnostics(t).into_iter().map(|d| d.in_file(&rel)));
            }
            Ok(Checked {
                diagnostics,
                analysis: None,
                notes: Vec::new(),
                took: Duration::ZERO,
            })
        }
        fn text(&mut self, file: &Path) -> Option<String> {
            self.buffers.get(file).cloned()
        }
    }

    fn server() -> (Server, Rc<RefCell<Vec<bool>>>) {
        let fake = Fake::default();
        let checks = Rc::clone(&fake.checks);
        let mut s = Server::new(Box::new(fake));
        let out = s.handle(vec![json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"capabilities": {}}})]);
        assert_eq!(
            out[0]["result"]["capabilities"]["positionEncoding"],
            "utf-16"
        );
        (s, checks)
    }

    fn open(uri: &str, text: &str) -> Value {
        json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {"textDocument": {"uri": uri, "version": 1, "text": text}}})
    }

    fn change(uri: &str, version: i64, text: &str) -> Value {
        json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}})
    }

    fn published<'v>(out: &'v [Value], uri: &str) -> Vec<&'v Value> {
        out.iter()
            .filter(|v| {
                v["method"] == "textDocument/publishDiagnostics" && v["params"]["uri"] == uri
            })
            .collect()
    }

    #[test]
    fn edits_in_one_batch_are_checked_once_and_requests_see_them() {
        let (mut s, checks) = server();
        let out = s.handle(vec![open("file:///m/a.pta", "component A {}\n")]);
        assert_eq!(*checks.borrow(), [true], "an open is the full check");
        assert_eq!(
            published(&out, "file:///m/a.pta")[0]["params"]["diagnostics"],
            json!([])
        );
        // Three edits typed during a check: one front-end check, at the newest text.
        let out = s.handle(vec![
            change("file:///m/a.pta", 2, "component A {\n    var = 1\n}\n"),
            change("file:///m/a.pta", 3, "component A {\n    var = 2\n}\n"),
            change("file:///m/a.pta", 4, "component A {\n    var = 3\n}\n"),
        ]);
        assert_eq!(*checks.borrow(), [true, false]);
        let p = published(&out, "file:///m/a.pta");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0]["params"]["version"], 4);
        assert_eq!(p[0]["params"]["diagnostics"][0]["code"], "P0101");
        // With nothing waiting, the full check follows, at the same version.
        assert!(s.has_idle_work());
        let out = s.idle();
        assert_eq!(*checks.borrow(), [true, false, true]);
        assert_eq!(
            published(&out, "file:///m/a.pta")[0]["params"]["version"],
            4
        );
        assert!(!s.has_idle_work());
        // Fixed: the error is cleared with an empty list.
        let out = s.handle(vec![change("file:///m/a.pta", 5, "component A {}\n")]);
        assert_eq!(
            published(&out, "file:///m/a.pta")[0]["params"]["diagnostics"],
            json!([])
        );
        // A save before the editor was idle is the full check, and nothing follows it.
        s.handle(vec![json!({"jsonrpc": "2.0", "method": "textDocument/didSave", "params": {"textDocument": {"uri": "file:///m/a.pta"}}})]);
        assert_eq!(*checks.borrow(), [true, false, true, false, true]);
        assert!(!s.has_idle_work());
    }

    #[test]
    fn a_request_cancelled_in_its_batch_is_answered_unworked() {
        let (mut s, _) = server();
        let out = s.handle(vec![
            json!({"jsonrpc": "2.0", "id": 7, "method": "textDocument/hover", "params": {"textDocument": {"uri": "file:///m/a.pta"}, "position": {"line": 0, "character": 0}}}),
            json!({"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 7}}),
        ]);
        assert_eq!(out[0]["id"], 7);
        assert_eq!(out[0]["error"]["code"], code::REQUEST_CANCELLED);
    }

    #[test]
    fn requests_wait_for_initialize_and_end_with_shutdown() {
        let mut s = Server::new(Box::new(Fake::default()));
        let out = s.handle(vec![
            json!({"jsonrpc": "2.0", "id": 1, "method": "shutdown"}),
        ]);
        assert_eq!(out[0]["error"]["code"], code::SERVER_NOT_INITIALIZED);
        let (mut s, _) = server();
        let out = s.handle(vec![
            json!({"jsonrpc": "2.0", "id": 1, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ]);
        assert_eq!(out[0]["result"], Value::Null);
        assert!(s.exited());
        assert_eq!(s.exit_code(), 0);
    }

    #[test]
    fn a_closed_file_in_no_mod_is_cleared() {
        let (mut s, checks) = server();
        let out = s.handle(vec![open("file:///x/a.pta", "component {\n")]);
        assert!(checks.borrow().is_empty(), "no mod, no check");
        assert_eq!(
            published(&out, "file:///x/a.pta")[0]["params"]["diagnostics"][0]["code"],
            "P0101"
        );
        let out = s.handle(vec![json!({"jsonrpc": "2.0", "method": "textDocument/didClose", "params": {"textDocument": {"uri": "file:///x/a.pta"}}})]);
        assert_eq!(
            published(&out, "file:///x/a.pta")[0]["params"]["diagnostics"],
            json!([])
        );
    }

    #[test]
    fn files_changed_outside_the_editor_are_checked_when_the_client_watches() {
        let fake = Fake::default();
        let checks = Rc::clone(&fake.checks);
        let mut s = Server::new(Box::new(fake));
        let out = s.handle(vec![
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}}}),
            json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}),
        ]);
        assert!(
            out.iter()
                .any(|v| v["method"] == "client/registerCapability"),
            "{out:#?}"
        );
        s.handle(vec![open("file:///m/a.pta", "component A {}\n")]);
        s.handle(vec![json!({"jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles", "params": {"changes": [{"uri": "file:///m/data/x.ron", "type": 2}]}})]);
        assert_eq!(*checks.borrow(), [true, true]);
    }
}
