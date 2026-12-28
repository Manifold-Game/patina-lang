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
//! - Completion and signature help read the receiver's type from a speculative
//!   check ([`Server::probe`]); a definition outside the mod is found in the host's
//!   prelude or the dependency's own files ([`Server::place`]).
//! - The compiler's types are interned for good unless collected: between batches,
//!   when more are interned than twice what a check keeps live, the server drops
//!   its analyses and asks the mods to collect them ([`Server::collect_types`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use patina_db::Analysis;
use patina_sema::Diagnostic;
use serde_json::{Value, json};

use crate::complete::{self, Context};
use crate::nav::Place;
use crate::rpc::{self, Message, code};
use crate::text::{Encoding, Lines, apply_change};
use crate::{Checked, Mods, convert, data, nav, rename, tokens};

/// Interned types the server lets pile up before it asks for a collection, at the
/// least (`initializationOptions.collectTypesAt` sets it).
const COLLECT_AT: usize = 8192;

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
    /// When the last check began to read the files: one changed on disk since is not
    /// what it read.
    read_at: Option<SystemTime>,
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
    /// Collect the compiler's types when more than this many are interned.
    collect_at: usize,
    /// The least [`Self::collect_at`].
    collect_min: usize,
    /// A collection ran: the next check says how many types are live.
    measure_live: bool,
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
            collect_at: COLLECT_AT,
            collect_min: COLLECT_AT,
            measure_live: false,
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
                    // A request that trips over a compiler bug is answered with it,
                    // and the server goes on.
                    let answer = catch(|| self.request(&method, &params, &mut out))
                        .unwrap_or_else(|panic| Err((code::INTERNAL_ERROR, panic)));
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
            self.collect_types(&mut out);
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
        self.collect_types(&mut out);
        out
    }

    /// Between batches, with no check running: when the interned types have grown
    /// past twice what checks keep live, drop the analyses and have the mods collect
    /// them (`patina_sema::ty::collect`). Each edit to a struct's declaration interns
    /// a new shape, so a long session would otherwise keep every one ever typed.
    fn collect_types(&mut self, out: &mut Vec<Value>) {
        let n = patina_sema::ty::interned();
        if self.measure_live {
            // The first checks after a collection: what is live.
            if n > 0 {
                self.collect_at = self.collect_min.max(2 * n);
                self.measure_live = false;
            }
            return;
        }
        if n <= self.collect_at {
            return;
        }
        for m in self.roots.values_mut() {
            m.analysis = None;
            m.stale = true;
        }
        if self.mods.collect_types() {
            out.push(log(&format!(
                "patina: collected the compiler's types ({n} interned)"
            )));
            self.measure_live = true;
        } else {
            // This process keeps its types: ask again at twice as many.
            self.collect_at = 2 * n;
        }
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
                        let hover = if rel.ends_with(".ron") && s.mods.data_file_is_own(a, rel) {
                            s.mods.data_hover(a, rel, text, offset)
                        } else if rel.ends_with(".ron") {
                            data::hover(a, rel, text, offset)
                        } else {
                            nav::hover(a, rel, text, offset, &mut |m| s.mods.version_of(path, m))
                        };
                        hover.map(|h| h.json(&Lines::new(text), s.enc))
                    })
                    .unwrap_or(Value::Null))
            }
            "textDocument/definition" => {
                let (uri, offset) = self.at(params)?;
                let found = self.with_analysis(&uri, out, |s, a, root, rel| {
                    let text = &s.docs[&uri].text;
                    let place = if rel.ends_with(".ron") && s.mods.data_file_is_own(a, rel) {
                        s.mods.data_definition(a, rel, text, offset)
                    } else if rel.ends_with(".ron") {
                        data::definition(a, rel, text, offset)
                    } else {
                        nav::definition(a, rel, text, offset)
                    }?;
                    Some((root.to_path_buf(), place))
                });
                Ok(found
                    .and_then(|(root, place)| self.place(&root, place, out))
                    .unwrap_or(Value::Null))
            }
            "textDocument/prepareRename" => {
                let (uri, offset) = self.at(params)?;
                let found = self.with_analysis(&uri, out, |s, a, _, rel| {
                    Some(rename::prepare(a, rel, &s.docs[&uri].text, offset))
                });
                match found {
                    Some(Ok(Some((range, name)))) => {
                        let text = &self.docs[&uri].text;
                        Ok(json!({
                            "range": Lines::new(text).range_json(range, self.enc),
                            "placeholder": name,
                        }))
                    }
                    Some(Err(why)) => Err((code::INVALID_REQUEST, why)),
                    _ => Ok(Value::Null),
                }
            }
            "textDocument/rename" => {
                let (uri, offset) = self.at(params)?;
                let new = params
                    .get("newName")
                    .and_then(Value::as_str)
                    .ok_or((code::INVALID_PARAMS, "no newName".to_string()))?
                    .to_string();
                let done = self.with_analysis(&uri, out, |s, a, root, rel| {
                    Some(
                        rename::rename(a, rel, &s.docs[&uri].text, offset, &new)
                            .map(|r| (root.to_path_buf(), r)),
                    )
                });
                let (root, renamed) = match done {
                    Some(Ok(r)) => r,
                    Some(Err(why)) => return Err((code::INVALID_REQUEST, why)),
                    None => return Ok(Value::Null),
                };
                if let Err(why) = self.rename_keeps_meaning(&root, &renamed, &new) {
                    return Err((code::INVALID_REQUEST, why));
                }
                let mut changes = serde_json::Map::new();
                for (file, edits) in &renamed.edits {
                    let path = root.join(file);
                    let Some(text) = self.text_of(&path) else {
                        return Err((
                            code::INVALID_REQUEST,
                            format!("{file} can't be read: nothing renamed"),
                        ));
                    };
                    let lines = Lines::new(&text);
                    let edits: Vec<Value> = edits
                        .iter()
                        .map(|(r, insert)| {
                            json!({ "range": lines.range_json(*r, self.enc), "newText": insert })
                        })
                        .collect();
                    changes.insert(self.uri_of(&path), Value::Array(edits));
                }
                for note in &renamed.notes {
                    out.push(rpc::notification(
                        "window/showMessage",
                        json!({ "type": 2, "message": note }),
                    ));
                }
                Ok(json!({ "changes": changes }))
            }
            "textDocument/completion" => {
                let (uri, offset) = self.at(params)?;
                Ok(self
                    .completion(&uri, offset, out)
                    .unwrap_or_else(|| json!({ "isIncomplete": false, "items": [] })))
            }
            "textDocument/signatureHelp" => {
                let (uri, offset) = self.at(params)?;
                Ok(self
                    .signature_help(&uri, offset, out)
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
            "textDocument/semanticTokens/full" | "textDocument/semanticTokens/range" => {
                let uri = doc_uri(params)?;
                let Some(doc) = self.docs.get(&uri) else {
                    return Ok(Value::Null);
                };
                // A script's words; a data or screen file has none.
                if doc
                    .path
                    .as_deref()
                    .is_some_and(|p| p.extension().is_some_and(|e| e != "pta"))
                {
                    return Ok(json!({ "data": [] }));
                }
                let text = doc.text.clone();
                let within = if method.ends_with("/range") {
                    Some(
                        params
                            .get("range")
                            .and_then(|r| Lines::new(&text).range_of(r, self.enc))
                            .ok_or((code::INVALID_PARAMS, "no range".to_string()))?,
                    )
                } else {
                    None
                };
                // With the mod's check, when there is one.
                let found = self.with_analysis(&uri, out, |_, a, _, rel| {
                    Some(tokens::tokens(&text, Some((a, rel))))
                });
                let found = found.unwrap_or_else(|| tokens::tokens(&text, None));
                Ok(tokens::encode(&text, &found, within, self.enc))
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
            if let Some(n) = options.get("collectTypesAt").and_then(Value::as_u64) {
                self.collect_min = n as usize;
                self.collect_at = n as usize;
            }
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
                "completionProvider": { "triggerCharacters": [".", "@"] },
                "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
                "codeActionProvider": { "codeActionKinds": ["quickfix"] },
                "documentFormattingProvider": true,
                "renameProvider": { "prepareProvider": true },
                "semanticTokensProvider": {
                    "legend": tokens::legend(),
                    "full": true,
                    "range": true,
                },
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
                    .is_some_and(|m| {
                        // A file made or changed on disk since that check, which no
                        // event told of, is not what it read.
                        let changed = path
                            .as_deref()
                            .and_then(|p| p.metadata().ok()?.modified().ok())
                            .is_some_and(|at| m.read_at.is_none_or(|read| at >= read));
                        m.checked && m.owed.is_none() && !changed
                    });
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
        if let Some(m) = self.roots.get_mut(root) {
            m.read_at = Some(SystemTime::now());
        }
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

    /// Whether the mod in `root` still builds as it did, and means the same, with
    /// `renamed`'s edits made: it is checked with them in the buffers, which are then
    /// put back.
    fn rename_keeps_meaning(
        &mut self,
        root: &Path,
        renamed: &rename::Renamed,
        new: &str,
    ) -> Result<(), String> {
        let Some(before) = self.roots.get(root).and_then(|m| m.analysis.clone()) else {
            return Ok(());
        };
        let errors = |c: &Checked| -> Vec<Diagnostic> {
            (c.diagnostics.iter().filter(|d| d.is_error()).cloned()).collect()
        };
        let Ok(was) = self.mods.check(root, false) else {
            return Ok(());
        };
        let mut held = Vec::new();
        for (file, edits) in &renamed.edits {
            let path = root.join(file);
            let Some(text) = self.text_of(&path) else {
                continue;
            };
            let open = self
                .docs
                .values()
                .any(|d| d.path.as_deref() == Some(&path))
                .then(|| text.clone());
            self.mods
                .set_buffer(&path, Some(rename::edited(&text, edits)));
            held.push((path, open));
        }
        let now = catch(|| self.mods.check(root, false));
        for (path, text) in held {
            self.mods.set_buffer(&path, text);
        }
        // What the mods hold of it is the edited text: the next question checks again.
        if let Some(m) = self.roots.get_mut(root) {
            m.stale = true;
        }
        let Ok(Ok(now)) = now else {
            return Ok(());
        };
        // Meaning first: it says which name is taken, where an error says what follows.
        if let Some(after) = &now.analysis {
            rename::same_meaning(&before, after, &renamed.edits, new)?;
        }
        if errors(&was).is_empty()
            && let Some(d) = errors(&now).first()
        {
            return Err(format!(
                "renamed to `{new}`, the program would no longer build: {}",
                d.message
            ));
        }
        Ok(())
    }

    /// A location in `path`, whose text is the open document's or the disk's.
    fn location(&mut self, path: &Path, range: patina_syntax::TextRange) -> Option<Value> {
        let text = self.text_of(path)?;
        Some(json!({
            "uri": self.uri_of(path),
            "range": Lines::new(&text).range_json(range, self.enc),
        }))
    }

    /// A location in a file the mods keep for the editor (`text` is its text).
    fn kept(&mut self, name: &str, text: &str, range: patina_syntax::TextRange) -> Option<Value> {
        let path = self.mods.keep(name, text)?;
        Some(json!({
            "uri": convert::path_to_uri(&path),
            "range": Lines::new(text).range_json(range, self.enc),
        }))
    }

    /// Where a declaration is, as a location: a file of the mod in `root`; the host's
    /// prelude (a file the mods keep); a dependency's own file when its folder is
    /// known, else its surface as the mod sees it.
    fn place(&mut self, root: &Path, place: Place, out: &mut Vec<Value>) -> Option<Value> {
        match place {
            Place::Mod(file, range) => self.location(&root.join(file), range),
            Place::Prelude(decl) => {
                let prelude = self.mods.prelude(root)?;
                let tree = patina_syntax::parse_file(&prelude.text).tree;
                let range = nav::find_decl(&tree, &decl)?;
                self.kept(&prelude.name, &prelude.text, range)
            }
            Place::Dep(module, decl) => {
                if let Some(dir) = self.mods.folder_of(root, &module) {
                    self.refresh(&dir, out);
                    let found = self
                        .roots
                        .get(&dir)
                        .and_then(|m| m.analysis.clone())
                        .and_then(|a| {
                            a.files[..a.own_files].iter().find_map(|(file, _, parse)| {
                                nav::find_decl(&parse.tree, &decl).map(|r| (file.clone(), r))
                            })
                        });
                    if let Some((file, range)) = found {
                        return self.location(&dir.join(file), range);
                    }
                }
                let a = self.roots.get(root)?.analysis.clone()?;
                let surface = format!("deps/{module}.pta");
                let (_, text, parse) = a.files.iter().find(|(p, ..)| *p == surface)?;
                let range = nav::find_decl(&parse.tree, &decl)?;
                self.kept(&format!("{module}.pta"), text, range)
            }
        }
    }

    /// The open document `uri`: its mod's folder, its path, its path in the mod and
    /// its text.
    fn doc_in_mod(&self, uri: &str) -> Option<(PathBuf, PathBuf, String, String)> {
        let doc = self.docs.get(uri)?;
        let root = doc.root.clone()?;
        let path = doc.path.clone()?;
        let rel = rel_path(&root, &path)?;
        Some((root, path, rel, doc.text.clone()))
    }

    /// The type of the expression `text[recv]` where it is written: the mod checked
    /// once more with `let patina_complete = <that text>` above the statement that
    /// holds it, and `text[cut]` (what is being typed after it) left out. The
    /// editor's buffer is put back after; the check publishes nothing.
    fn probe(
        &mut self,
        root: &Path,
        path: &Path,
        rel: &str,
        text: &str,
        recv: (u32, u32),
        cut: (u32, u32),
    ) -> Option<(Arc<Analysis>, patina_sema::Ty)> {
        let tree = patina_syntax::parse_file(text).tree;
        let stmt = statement_start(&tree, recv.0)?;
        let line = text[..stmt].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = text[line..]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let mut spec = String::with_capacity(text.len() + 64);
        spec.push_str(&text[..stmt]);
        spec.push_str(&format!(
            "let {} = {}\n{indent}",
            complete::PROBE,
            &text[recv.0 as usize..recv.1 as usize]
        ));
        spec.push_str(&text[stmt..cut.0 as usize]);
        spec.push_str(&text[cut.1 as usize..]);
        self.mods.set_buffer(path, Some(spec));
        let started = Instant::now();
        let checked = catch(|| self.mods.check(root, false));
        self.timings.checks.push((false, started.elapsed()));
        self.mods.set_buffer(path, Some(text.to_string()));
        let a = checked.ok()?.ok()?.analysis?;
        let ty = complete::probed(&a, rel)?;
        Some((a, ty))
    }

    /// The signature of the call the cursor at `offset` is in the arguments of.
    fn call_sig(
        &mut self,
        a: &Analysis,
        (root, path, rel, text): (&Path, &Path, &str, &str),
        call: &complete::Call,
        offset: u32,
    ) -> Option<complete::Sig> {
        match call.recv {
            Some(recv) => {
                let (probed, ty) = self.probe(root, path, rel, text, recv, (recv.1, offset))?;
                complete::sig_on(&probed, ty, &call.name)
            }
            None => complete::sig_named(a, rel, offset, &call.name),
        }
    }

    fn completion(&mut self, uri: &str, offset: u32, out: &mut Vec<Value>) -> Option<Value> {
        let (root, path, rel, text) = self.doc_in_mod(uri)?;
        // A data file of a kind the mod declares: read up to the cursor, as typed [Q2].
        if rel.ends_with(".ron") {
            self.refresh(&root, out);
            let a = self.roots.get(&root)?.analysis.clone()?;
            let (from, items) = if self.mods.data_file_is_own(&a, &rel) {
                self.mods.data_completion(&a, &rel, &text, offset)?
            } else {
                data::completion(&a, &rel, &text, offset)?
            };
            let range =
                Lines::new(&text).range_json(patina_syntax::TextRange::new(from, offset), self.enc);
            return Some(complete::items_json(&items, range));
        }
        let ctx = complete::context(&text, offset)?;
        self.refresh(&root, out);
        let a = self.roots.get(&root)?.analysis.clone()?;
        let here = (root.as_path(), path.as_path(), rel.as_str(), text.as_str());
        let (from, items) = match ctx {
            Context::Member { recv, from } => {
                let written = &text[recv.0 as usize..recv.1 as usize];
                match complete::type_cases(&a, written) {
                    // `Axis.`: the enum's cases.
                    Some(items) => (from, items),
                    None => {
                        let (probed, ty) =
                            self.probe(&root, &path, &rel, &text, recv, (recv.1, offset))?;
                        // What the code at the cursor may call: a brush's or a
                        // gizmo's own members there, and no others [E1].
                        let code = complete::unit_at(&a, &rel, offset);
                        let mut items = complete::members(&probed, ty, code);
                        // A keyed data type's members beyond the core's are the
                        // host's (Manifold's block read as a kind) [B6].
                        if let patina_sema::Ty::Keyed(key) = ty {
                            items.extend(self.mods.keyed_members(&probed, &key));
                        }
                        (from, items)
                    }
                }
            }
            Context::Case { dot, from } => {
                let ty = self.expected_type(&a, here, dot, offset)?;
                (from, complete::cases(&a, ty))
            }
            Context::Asset { from } => {
                // The kind the argument takes, when the call is known.
                let kind = complete::call_at(&text, from.saturating_sub(1)).and_then(|call| {
                    let sig = self.call_sig(&a, here, &call, from.saturating_sub(1))?;
                    complete::asset_kind(&a, complete::arg_type(&sig, &call)?)
                });
                (from, complete::assets(&a, kind.as_deref()))
            }
            Context::Event { from } => (from, complete::events(&a, &rel, offset)),
            Context::Dependency { from } => (from, complete::dependencies(&a)),
            Context::Name { from } => (from, complete::names(&a, &rel, offset)),
        };
        let range =
            Lines::new(&text).range_json(patina_syntax::TextRange::new(from, offset), self.enc);
        Some(complete::items_json(&items, range))
    }

    /// The type a case written at `dot` must be of: the `match`'s, in an arm's
    /// pattern; the argument's, in a call; the other side's, after `==`, `!=` or `=`.
    fn expected_type(
        &mut self,
        a: &Analysis,
        here: (&Path, &Path, &str, &str),
        dot: u32,
        offset: u32,
    ) -> Option<patina_sema::Ty> {
        let (root, path, rel, text) = here;
        let line = text[..dot as usize].rfind('\n').map_or(0, |i| i + 1);
        let before = text[line..dot as usize].trim_end();
        if (before.trim().is_empty() || before.ends_with(','))
            && let Some(ty) = complete::matched_type(a, rel, dot)
        {
            return Some(ty);
        }
        if let Some(call) = complete::call_at(text, dot)
            && let Some(sig) = self.call_sig(a, here, &call, dot)
            && let Some(ty) = complete::arg_type(&sig, &call)
        {
            return Some(ty);
        }
        let op = ["==", "!=", "="].iter().find(|op| before.ends_with(**op))?;
        let left_end = before.len() - op.len();
        let left = text[line..line + left_end].trim_end();
        let end = (line + left.len()) as u32;
        let start = complete::receiver_start(text, end)?;
        let (_, ty) = self.probe(root, path, rel, text, (start, end), (dot, offset))?;
        Some(ty)
    }

    fn signature_help(&mut self, uri: &str, offset: u32, out: &mut Vec<Value>) -> Option<Value> {
        let (root, path, rel, text) = self.doc_in_mod(uri)?;
        if rel.ends_with(".ron") {
            return None;
        }
        let call = complete::call_at(&text, offset)?;
        self.refresh(&root, out);
        let a = self.roots.get(&root)?.analysis.clone()?;
        let here = (root.as_path(), path.as_path(), rel.as_str(), text.as_str());
        let sig = self.call_sig(&a, here, &call, offset)?;
        Some(complete::signature_json(&sig, &call))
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
        let analysis = self.roots.get(root).and_then(|m| m.analysis.clone());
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
                let fix = match (&analysis, d.code) {
                    (Some(a), code) if patina_sema::items::respells(code) => {
                        match rename::everywhere(a, &d.file, fix) {
                            Some(whole) => whole,
                            None => continue,
                        }
                    }
                    _ => fix.clone(),
                };
                let fix = &fix;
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
        rel.iter()
            .map(|c| c.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
    )
}

/// Where the statement holding `offset` starts: the innermost node a block holds
/// (a body's statement, an arm's block's), at its first token.
fn statement_start(tree: &patina_syntax::SyntaxNode, offset: u32) -> Option<usize> {
    let path = nav::path_to(tree, offset);
    let at = path
        .windows(2)
        .rposition(|w| w[0].kind == patina_syntax::SyntaxKind::Block)?;
    let stmt = path[at + 1];
    stmt.descendant_tokens()
        .into_iter()
        .find(|t| !t.kind.is_trivia() && t.kind != patina_syntax::SyntaxKind::Newline)
        .map(|t| t.range.start as usize)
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
        .map(Diagnostic::syntax)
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
#[path = "../tests/src/server_test.rs"]
mod tests;
