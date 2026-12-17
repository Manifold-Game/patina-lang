//! `patina lsp` end to end: the core's `patina` started as an editor starts it, spoken
//! to over stdin and stdout. It finds the project of the file an editor opens, says
//! what is wrong with it, answers hover, definition and formatting, and exits when
//! told to.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

/// How long a message may take: the first check builds the mod.
const WAIT: Duration = Duration::from_secs(120);

/// The script the editor opens: one mistake (`prnt`, P0208), and a line `patina fmt`
/// would lay out differently.
const SCRIPT: &str = "actor Hello {
    var count=0

    on tick {
        count += 1
        print(\"tick {clock.now()}: {count}\")
    }

    fn greet() {
        prnt(\"hello\")
    }
}
";

/// A toy project of [`SCRIPT`], in a folder of its own.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-toy-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::write(
        dir.join("patina.toml"),
        "[package]\nname = \"hello\"\nhost = \"toy\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("scripts/hello.pta"), SCRIPT).unwrap();
    dir
}

/// A path as a `file://` URI, as an editor writes it.
fn uri(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('\\', "/");
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    format!("file://{}", s.replace(' ', "%20"))
}

/// The server, its input, and what it sends, a message at a time.
struct Client {
    child: Child,
    input: ChildStdin,
    output: Receiver<Value>,
    next_id: i64,
}

impl Client {
    fn start() -> Client {
        let mut child = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
            .args(["lsp", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("patina lsp starts");
        let input = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, output) = channel();
        std::thread::spawn(move || {
            while let Some(frame) = read_frame(&mut stdout) {
                if tx.send(frame).is_err() {
                    break;
                }
            }
        });
        Client {
            child,
            input,
            output,
            next_id: 0,
        }
    }

    fn send(&mut self, message: Value) {
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Send a request and wait for its answer: its `result`.
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let answer = self.wait_for(|m| m["id"] == id && m.get("method").is_none());
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// The first message that `pick` takes, skipping the rest.
    fn wait_for(&mut self, pick: impl Fn(&Value) -> bool) -> Value {
        loop {
            let m = self
                .output
                .recv_timeout(WAIT)
                .expect("the server answers in time");
            if pick(&m) {
                return m;
            }
        }
    }
}

/// One `Content-Length` frame, as JSON. None when the stream ends.
fn read_frame(input: &mut impl BufRead) -> Option<Value> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(n) = line.strip_prefix("Content-Length:") {
            len = n.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0; len?];
    input.read_exact(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}

/// The line and UTF-16 column of the first `word` in [`SCRIPT`].
fn position(word: &str) -> Value {
    let at = SCRIPT.find(word).expect("the word is in the script");
    let line = SCRIPT[..at].matches('\n').count();
    let col = at - SCRIPT[..at].rfind('\n').map_or(0, |n| n + 1);
    json!({"line": line, "character": col})
}

#[test]
fn an_editor_sees_errors_hover_definition_and_formatting() {
    let dir = project("e2e");
    let file = uri(&dir.join("scripts/hello.pta"));
    let mut c = Client::start();

    let init = c.request(
        "initialize",
        json!({"processId": null, "rootUri": uri(&dir), "capabilities": {}}),
    );
    let caps = &init["capabilities"];
    assert_eq!(caps["hoverProvider"], true, "{init}");
    assert_eq!(caps["documentFormattingProvider"], true, "{init}");
    c.notify("initialized", json!({}));

    // Opening the file checks its project, found from the file's folder.
    c.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": file, "languageId": "patina", "version": 1, "text": SCRIPT}}),
    );
    let published = c.wait_for(|m| {
        m["method"] == "textDocument/publishDiagnostics"
            && m["params"]["uri"]
                .as_str()
                .is_some_and(|u| u.ends_with("/scripts/hello.pta"))
    });
    let diagnostics = published["params"]["diagnostics"].as_array().unwrap();
    let missing = diagnostics
        .iter()
        .find(|d| d["code"] == "P0208")
        .unwrap_or_else(|| panic!("P0208 for `prnt`: {published}"));
    assert_eq!(missing["range"]["start"], position("prnt"), "{missing}");

    // Hover over a var: its declaration.
    let hover = c.request(
        "textDocument/hover",
        json!({"textDocument": {"uri": file}, "position": position("count")}),
    );
    assert!(hover.to_string().contains("count"), "{hover}");

    // A host's function goes to the toy's prelude.
    let mut at = position("now()");
    at["character"] = json!(at["character"].as_u64().unwrap() + 1);
    let definition = c.request(
        "textDocument/definition",
        json!({"textDocument": {"uri": file}, "position": at}),
    );
    assert!(definition.to_string().contains("toy.pta"), "{definition}");

    // Formatting lays out `var count=0` as `patina fmt` does.
    let edits = c.request(
        "textDocument/formatting",
        json!({"textDocument": {"uri": file}, "options": {"tabSize": 4, "insertSpaces": true}}),
    );
    assert_eq!(
        edits,
        json!([{"newText": " = ", "range": {
            "start": {"line": 1, "character": 13},
            "end": {"line": 1, "character": 14},
        }}]),
        "the one change: `=` spaced"
    );

    assert_eq!(c.request("shutdown", Value::Null), Value::Null);
    c.notify("exit", Value::Null);
    let status = c.child.wait().unwrap();
    assert_eq!(status.code(), Some(0), "exit after shutdown is 0");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_refuses_an_argument_it_does_not_know() {
    let out = Command::new(env!("CARGO_BIN_EXE_patina-toy"))
        .args(["lsp", "--engine", "x"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("`lsp` doesn't take `--engine`"), "{err}");
}
