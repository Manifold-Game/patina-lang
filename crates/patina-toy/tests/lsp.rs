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
        let answer = self.ask(method, params);
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// Send a request and wait for its answer, an error too.
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.wait_for(|m| m["id"] == id && m.get("method").is_none())
    }

    /// Say hello to the server for the project at `dir`.
    fn initialize(&mut self, dir: &Path) {
        let params = json!({"processId": null, "rootUri": uri(dir), "capabilities": {}});
        self.request("initialize", params);
        self.notify("initialized", json!({}));
    }

    /// Open `file` as `text`, and what is then wrong with it: the codes.
    fn open(&mut self, file: &str, text: &str) -> Vec<String> {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": file, "languageId": "patina", "version": 1, "text": text}}),
        );
        let end = file.rsplit('/').next().unwrap().to_string();
        let said = self.wait_for(|m| {
            m["method"] == "textDocument/publishDiagnostics"
                && m["params"]["uri"]
                    .as_str()
                    .is_some_and(|u| u.ends_with(&end))
        });
        let found = said["params"]["diagnostics"].as_array().unwrap();
        found
            .iter()
            .map(|d| d["code"].as_str().unwrap_or_default().to_string())
            .collect()
    }

    /// Tell the server to stop, and wait until it has.
    fn stop(mut self) {
        self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        assert_eq!(self.child.wait().unwrap().code(), Some(0));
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
    position_in(SCRIPT, word)
}

/// The line and UTF-16 column of the first `word` in `text`.
fn position_in(text: &str, word: &str) -> Value {
    let at = text.find(word).expect("the word is in the script");
    let line = text[..at].matches('\n').count();
    let col = at - text[..at].rfind('\n').map_or(0, |n| n + 1);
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

/// A script whose names a rename could take the meaning of.
const NAMES: &str = "let top = 100

fn helper(n: int) -> int => n + 1

actor Tally {
    var seen: [int] = []
    var held: [string: int] = [:]
    var turn = 1

    fn next(n: int) -> int => helper(n)

    on start {
        let near = 5
        seen.add(near)
        held[\"a\"] = next(turn)
        print(\"{turn + top + near} {seen.count} {held.count}\")
    }
}
";

#[test]
fn a_rename_changes_every_use_and_never_what_the_program_means() {
    let dir = project("rename");
    std::fs::remove_file(dir.join("scripts/hello.pta")).unwrap();
    let path = dir.join("scripts/names.pta");
    std::fs::write(&path, NAMES).unwrap();
    let file = uri(&path);
    let mut c = Client::start();
    c.initialize(&dir);
    assert_eq!(c.open(&file, NAMES), [""; 0]);
    let mut rename = |word: &str, to: &str| {
        c.ask(
            "textDocument/rename",
            json!({"textDocument": {"uri": file}, "position": position_in(NAMES, word), "newName": to}),
        )
    };
    // A list's and a map's changes are uses of it too.
    for (word, uses) in [("seen", 3), ("held", 3), ("turn", 3)] {
        let answer = rename(word, "kept");
        let edits = answer["result"]["changes"].as_object().expect("edits");
        let edits = edits.values().flat_map(|e| e.as_array().unwrap());
        // Beside the uses, its declaration gains ` was <word>`.
        let n = edits.filter(|e| e["newText"] == "kept").count();
        assert_eq!(n, uses, "{word}: {answer}");
    }
    // A name something in reach already has would change what a line means.
    for (word, to) in [
        ("turn", "top"),
        ("turn", "near"),
        ("next", "helper"),
        ("turn", "true"),
        ("Tally", "Task"),
    ] {
        let answer = rename(word, to);
        assert!(answer.get("error").is_some(), "{word} to {to}: {answer}");
    }
    c.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_changed_on_disk_is_read_again_when_it_is_opened() {
    let dir = project("reopened");
    let other = dir.join("scripts/other.pta");
    let good = "actor Other {\n    on start {\n        print(\"x\")\n    }\n}\n";
    let bad = good.replace("print", "prnt");
    std::fs::write(&other, good).unwrap();
    let mut c = Client::start();
    c.initialize(&dir);
    assert_eq!(
        c.open(&uri(&dir.join("scripts/hello.pta")), SCRIPT),
        ["P0208"]
    );
    // Another program writes the file, and this client watches no files.
    std::fs::write(&other, &bad).unwrap();
    assert_eq!(c.open(&uri(&other), &bad), ["P0208"]);
    c.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
