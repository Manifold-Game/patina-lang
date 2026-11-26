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
    let out = s.handle(vec![
        json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"capabilities": {}}}),
    ]);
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
        .filter(|v| v["method"] == "textDocument/publishDiagnostics" && v["params"]["uri"] == uri)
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
