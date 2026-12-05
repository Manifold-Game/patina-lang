//! Shared by the language server's tests: a client that drives `patina lsp` over its
//! stdin and stdout, and mod folders made of the examples' real files.
//!
//! These tests need the engine's files (`PATINA_MANIFOLD_ENGINE`, or the checkout
//! linked at `engine/`). Without them they fail; `PATINA_SKIP_ENGINE_TESTS=1` is the
//! one way to skip them, and it says so.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[path = "../../../patina-db/tests/review_driver_support/sources.rs"]
pub mod sources;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The engine checkout the tests read the host bundle from.
pub fn engine() -> Option<PathBuf> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("engine"));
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

/// A fresh folder for one test, under the target's own temporary folder.
pub fn folder(name: &str) -> PathBuf {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A fresh folder outside this checkout, so that no `engine/` link above it gives a
/// host bundle.
pub fn folder_outside(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

/// A mod made of an example folder's scripts, named `game` (the corpus's
/// namespace), with the corpus's catalog (`examples/assets.txt`), as the
/// conformance ladder compiles it.
pub fn example_mod(dir: &Path, example: &str) -> PathBuf {
    let m = dir.join("game");
    write(
        &m,
        "mod.toml",
        "[package]\nid = \"game\"\nname = \"game\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"game.component.wasm\"\ndata_format = 1\n\n[runtime]\nmemory = \"scratch\"\n",
    );
    write(&m, "assets.txt", &read("examples/assets.txt"));
    for e in std::fs::read_dir(root().join("examples/scripts").join(example))
        .unwrap()
        .flatten()
    {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "pta") {
            let name = e.file_name().to_string_lossy().into_owned();
            write(
                &m,
                &format!("scripts/{name}"),
                &std::fs::read_to_string(&p).unwrap(),
            );
        }
    }
    m
}

/// The base packs `names` and every pack they require (their `[deps]`, not the
/// optional ones), a pack after what it needs, from the base library checkout
/// (`PATINA_MANIFOLD_BASE`, else the `base/` link at the top of this repository): the
/// `with` of a test mod that depends on them.
pub fn base_packs(names: &[&str]) -> Vec<PathBuf> {
    fn visit(base: &Path, name: &str, out: &mut Vec<PathBuf>) {
        let dir = base.join(name);
        if out.contains(&dir) {
            return;
        }
        let toml = std::fs::read_to_string(dir.join("mod.toml"))
            .unwrap_or_else(|e| panic!("no base pack `{name}` in {}: {e}", base.display()));
        let mut in_deps = false;
        for line in toml.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.starts_with('[') {
                in_deps = line == "[deps]";
                continue;
            }
            if let Some((key, value)) = line.split_once('=').filter(|_| in_deps)
                && !(value.contains("optional") && value.contains("true"))
            {
                visit(base, key.trim().trim_matches('"'), out);
            }
        }
        out.push(dir);
    }
    let base = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    assert!(
        base.join("base-logic/mod.toml").is_file(),
        "no base library at {}: link a manifold-base checkout there (`ln -s <checkout> base`) \
         or set PATINA_MANIFOLD_BASE",
        base.display()
    );
    let mut out = Vec::new();
    for name in names {
        visit(&base, name, &mut out);
    }
    out
}

/// The client's options for the magpie (`tests/mods/patina-magpie`): its treasure and
/// its follow and flee are the base library's (base-items, base-creatures).
pub fn magpie_options() -> Value {
    json!({ "with": base_packs(&["base-items", "base-creatures"]) })
}

/// Copy a test mod's sources (never what a build left there) to `to`.
pub fn copy_test_mod(name: &str, to: &Path) {
    let from = root().join("tests/mods").join(name);
    for p in sources::sources(&root(), &from) {
        let dest = to.join(sources::rel(&from, &p));
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&p, dest).unwrap();
    }
}

/// The base packs the questbook builds on (base-quests' stream, base-teams' party,
/// base-items' purse) with what they need (ladder-on-base 2).
pub fn questbook_packs() -> Vec<PathBuf> {
    base_packs(&["base-quests", "base-teams", "base-items"])
}

/// The server's options for the questbook: its base packs ([`questbook_packs`]).
pub fn questbook_options() -> Value {
    json!({ "with": questbook_packs() })
}

/// The questbook of `examples/scripts/11-questbook`, the largest example, as the
/// end-to-end rig assembles it: `tests/mods/patina-quests` (its own task kind), the
/// example's scripts and its chapter under `data/quests/`, on the base packs
/// [`questbook_packs`] (opened with [`questbook_options`]). Returns the questbook's
/// folder.
pub fn questbook(dir: &Path) -> PathBuf {
    let m = dir.join("game");
    copy_test_mod("patina-quests", &m);
    let example = root().join("examples/scripts/11-questbook");
    for e in std::fs::read_dir(&example).unwrap().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "pta") {
            let name = e.file_name().to_string_lossy().into_owned();
            write(
                &m,
                &format!("scripts/{name}"),
                &std::fs::read_to_string(&p).unwrap(),
            );
        }
    }
    write(
        &m,
        "data/quests/harvest.ron",
        &std::fs::read_to_string(example.join("harvest.quest.ron")).unwrap(),
    );
    // What the rig's other folders declare (the base items, the ice golem, the
    // player pack carrying the progress and the purse), as the experience's catalog:
    // the example's own `assets.txt` in this mod's names.
    write(
        &m,
        "assets.txt",
        "item base:wheat_seeds\nitem base:bread\nprefab frostcraft:ice_golem\n\
         player_component game:quest_progress\nplayer_component base:coin_purse\n",
    );
    m
}

/// `patina build` of the mod in `dir`, as a developer's `patina watch` would leave
/// it: the component and the shape ledger the reload check compares with.
pub fn build(engine: &Path, dir: &Path, with: &[&Path]) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_patina"));
    cmd.arg("build").arg(dir).arg("--engine").arg(engine);
    for w in with {
        cmd.arg("--with").arg(w);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "patina build: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

pub fn uri(path: &Path) -> String {
    patina_lsp::convert::path_to_uri(path)
}

/// `patina lsp`, driven over its stdin and stdout.
pub struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    from_server: Receiver<Value>,
    next_id: i64,
    /// Notifications that arrived while waiting for something else.
    pending: Vec<Value>,
    /// The text of each document the client has open.
    pub texts: std::collections::BTreeMap<String, (i64, String)>,
    /// What the server said it can do, answering `initialize`.
    pub capabilities: Value,
}

pub const WAIT: Duration = Duration::from_secs(60);

impl Client {
    /// Start the server and initialize it. `engine` is passed with `--engine`.
    pub fn start(engine: Option<&Path>, options: Value) -> Client {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_patina"));
        cmd.arg("lsp");
        if let Some(e) = engine {
            cmd.arg("--engine").arg(e);
        }
        let mut child = cmd
            .env_remove("PATINA_MANIFOLD_ENGINE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("patina lsp starts");
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Some(v) = read_frame(&mut r) {
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        let mut c = Client {
            stdin: child.stdin.take(),
            child,
            from_server: rx,
            next_id: 0,
            pending: Vec::new(),
            texts: Default::default(),
            capabilities: Value::Null,
        };
        let init = c.request(
            "initialize",
            json!({
                "processId": null,
                "rootUri": null,
                "capabilities": {},
                "initializationOptions": options,
            }),
        );
        assert_eq!(
            init["result"]["capabilities"]["hoverProvider"], true,
            "{init}"
        );
        c.capabilities = init["result"]["capabilities"].clone();
        c.notify("initialized", json!({}));
        c
    }

    pub fn send(&mut self, v: &Value) {
        let body = serde_json::to_vec(v).unwrap();
        let stdin = self.stdin.as_mut().expect("stdin open");
        write!(stdin, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        stdin.write_all(&body).unwrap();
        stdin.flush().unwrap();
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Bytes as they are, framing and all.
    pub fn send_raw(&mut self, bytes: &[u8]) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        stdin.write_all(bytes).unwrap();
        stdin.flush().unwrap();
    }

    /// Close the server's input and wait for it to exit: its exit code.
    pub fn wait(mut self) -> i32 {
        drop(self.stdin.take());
        wait_exit(&mut self.child)
    }

    pub fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Send a request without waiting: its id.
    pub fn send_request(&mut self, method: &str, params: Value) -> i64 {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// The whole response (`result` or `error`) to request `id`.
    pub fn response(&mut self, id: i64) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            let v = self
                .next(deadline)
                .unwrap_or_else(|| panic!("no answer to request {id}"));
            if v.get("id") == Some(&json!(id)) && v.get("method").is_none() {
                return v;
            }
            self.pending.push(v);
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send_request(method, params);
        self.response(id)
    }

    fn next(&mut self, deadline: Instant) -> Option<Value> {
        match self
            .from_server
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            Ok(v) => Some(v),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// The diagnostics published for `uri` at the document's current version (the
    /// next such, taking any already waiting first); publications for an older
    /// version are dropped.
    pub fn diagnostics(&mut self, uri: &str) -> Vec<Value> {
        let version = self.texts.get(uri).map(|(v, _)| *v);
        let about = |v: &Value| {
            v["method"] == "textDocument/publishDiagnostics" && v["params"]["uri"] == uri
        };
        let current = |v: &Value| {
            about(v) && version.is_none_or(|want| v["params"]["version"] == json!(want))
        };
        self.pending.retain(|v| !about(v) || current(v));
        if let Some(i) = self.pending.iter().position(current) {
            let v = self.pending.remove(i);
            return v["params"]["diagnostics"].as_array().unwrap().clone();
        }
        let is_for = current;
        let deadline = Instant::now() + WAIT;
        loop {
            let v = self
                .next(deadline)
                .unwrap_or_else(|| panic!("no diagnostics for {uri}"));
            if is_for(&v) {
                return v["params"]["diagnostics"].as_array().unwrap().clone();
            }
            self.pending.push(v);
        }
    }

    /// Wait for diagnostics of `uri` at its current version that `want` accepts (a
    /// front-end check's come first, the full check's after them).
    pub fn diagnostics_until(&mut self, uri: &str, want: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let deadline = Instant::now() + WAIT;
        loop {
            assert!(
                Instant::now() < deadline,
                "no diagnostics as wanted for {uri}"
            );
            let d = self.diagnostics(uri);
            if want(&d) {
                return d;
            }
        }
    }

    /// Forget every notification received so far.
    pub fn drain(&mut self) {
        while let Ok(v) = self.from_server.recv_timeout(Duration::from_millis(50)) {
            self.pending.push(v);
        }
        self.pending.clear();
    }

    pub fn open(&mut self, path: &Path) -> String {
        let text = std::fs::read_to_string(path).unwrap();
        self.open_text(path, &text)
    }

    pub fn open_text(&mut self, path: &Path, text: &str) -> String {
        let u = uri(path);
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": u, "languageId": "patina", "version": 1, "text": text } }),
        );
        self.texts.insert(u.clone(), (1, text.to_string()));
        u
    }

    /// Replace a document's whole text.
    pub fn change(&mut self, uri: &str, text: &str) {
        let (v, t) = self.texts.get_mut(uri).expect("open");
        *v += 1;
        *t = text.to_string();
        let v = *v;
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": v }, "contentChanges": [{ "text": text }] }),
        );
    }

    /// Apply LSP text edits to a document the client holds, and send the change as
    /// those ranges (incremental sync).
    pub fn apply(&mut self, uri: &str, edits: &[Value]) {
        let (v, t) = self.texts.get_mut(uri).expect("open");
        // Last first, so earlier ranges still hold.
        let mut sorted: Vec<&Value> = edits.iter().collect();
        sorted.sort_by_key(|e| {
            let s = &e["range"]["start"];
            std::cmp::Reverse((
                s["line"].as_u64().unwrap(),
                s["character"].as_u64().unwrap(),
            ))
        });
        let mut changes = Vec::new();
        for e in sorted {
            let change = json!({ "range": e["range"], "text": e["newText"] });
            patina_lsp::text::apply_change(t, &change, patina_lsp::text::Encoding::Utf16).unwrap();
            changes.push(change);
        }
        *v += 1;
        let v = *v;
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": v }, "contentChanges": changes }),
        );
    }

    pub fn text(&self, uri: &str) -> &str {
        &self.texts[uri].1
    }

    /// The LSP position of the `nth` (from 0) `needle` in the document, plus `into`
    /// characters.
    pub fn pos(&self, uri: &str, needle: &str, nth: usize, into: usize) -> Value {
        let t = self.text(uri);
        let at = t
            .match_indices(needle)
            .nth(nth)
            .unwrap_or_else(|| panic!("`{needle}` #{nth} in {uri}"))
            .0
            + into;
        let (line, ch) =
            patina_lsp::text::Lines::new(t).position(at as u32, patina_lsp::text::Encoding::Utf16);
        json!({ "line": line, "character": ch })
    }

    /// The completion items at `pos`.
    pub fn completion(&mut self, uri: &str, pos: Value) -> Vec<Value> {
        let r = self.request(
            "textDocument/completion",
            json!({ "textDocument": { "uri": uri }, "position": pos }),
        );
        r["result"]["items"].as_array().cloned().unwrap_or_default()
    }

    pub fn signature(&mut self, uri: &str, pos: Value) -> Value {
        let r = self.request(
            "textDocument/signatureHelp",
            json!({ "textDocument": { "uri": uri }, "position": pos }),
        );
        r["result"].clone()
    }

    pub fn definition(&mut self, uri: &str, pos: Value) -> Value {
        let r = self.request(
            "textDocument/definition",
            json!({ "textDocument": { "uri": uri }, "position": pos }),
        );
        r["result"].clone()
    }

    /// Wait for a `window/logMessage` holding `needle` (any already received
    /// first): its message.
    pub fn log_with(&mut self, needle: &str) -> String {
        let says = |v: &Value| {
            v["method"] == "window/logMessage"
                && v["params"]["message"]
                    .as_str()
                    .is_some_and(|m| m.contains(needle))
        };
        if let Some(i) = self.pending.iter().position(says) {
            return self.pending.remove(i)["params"]["message"]
                .as_str()
                .unwrap()
                .to_string();
        }
        let deadline = Instant::now() + WAIT;
        loop {
            let v = self
                .next(deadline)
                .unwrap_or_else(|| panic!("no log message with `{needle}`"));
            if says(&v) {
                return v["params"]["message"].as_str().unwrap().to_string();
            }
            self.pending.push(v);
        }
    }

    /// Wait for a `window/showMessage` holding `needle` (any already received
    /// first): its message.
    pub fn shown_with(&mut self, needle: &str) -> String {
        let says = |v: &Value| {
            v["method"] == "window/showMessage"
                && v["params"]["message"]
                    .as_str()
                    .is_some_and(|m| m.contains(needle))
        };
        if let Some(i) = self.pending.iter().position(says) {
            return self.pending.remove(i)["params"]["message"]
                .as_str()
                .unwrap()
                .to_string();
        }
        let deadline = Instant::now() + WAIT;
        loop {
            let v = self
                .next(deadline)
                .unwrap_or_else(|| panic!("no message shown with `{needle}`"));
            if says(&v) {
                return v["params"]["message"].as_str().unwrap().to_string();
            }
            self.pending.push(v);
        }
    }

    /// Whether a `window/logMessage` holding `needle` has arrived (taking it).
    pub fn pending_log(&mut self, needle: &str) -> bool {
        while let Ok(v) = self.from_server.try_recv() {
            self.pending.push(v);
        }
        let says = |v: &Value| {
            v["method"] == "window/logMessage"
                && v["params"]["message"]
                    .as_str()
                    .is_some_and(|m| m.contains(needle))
        };
        match self.pending.iter().position(says) {
            Some(i) => {
                self.pending.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn hover(&mut self, uri: &str, pos: Value) -> Value {
        let r = self.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": uri }, "position": pos }),
        );
        r["result"].clone()
    }

    /// End the session: `shutdown`, `exit`, and the exit code.
    pub fn stop(mut self) -> i32 {
        let r = self.request("shutdown", Value::Null);
        assert_eq!(r["result"], Value::Null, "{r}");
        self.notify("exit", Value::Null);
        drop(self.stdin.take());
        wait_exit(&mut self.child)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn wait_exit(child: &mut Child) -> i32 {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(s) = child.try_wait().unwrap() {
            return s.code().unwrap_or(-1);
        }
        assert!(Instant::now() < deadline, "the server did not exit");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_frame(r: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let l = line.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some(v) = l.strip_prefix("Content-Length:") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; len?];
    r.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The diagnostics that are errors.
/// The labels of completion items.
pub fn labels(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|i| i["label"].as_str().map(str::to_string))
        .collect()
}

/// The text a location's range covers in the file it names.
pub fn at_location(loc: &Value) -> (PathBuf, String) {
    let path = patina_lsp::convert::uri_to_path(loc["uri"].as_str().expect("a location"))
        .expect("a file URI");
    let text = std::fs::read_to_string(&path).unwrap();
    let said = covered(&text, &loc["range"]).to_string();
    (path, said)
}

pub fn errors(diags: &[Value]) -> Vec<&Value> {
    diags.iter().filter(|d| d["severity"] == 1).collect()
}

/// The text a diagnostic's range covers.
pub fn covered<'t>(text: &'t str, range: &Value) -> &'t str {
    let l = patina_lsp::text::Lines::new(text);
    let r = l
        .range_of(range, patina_lsp::text::Encoding::Utf16)
        .unwrap();
    &text[r.start as usize..r.end as usize]
}
