//! Patina's language server: `patina lsp` (spec: `specs/tools-lsp.md` of the design
//! review; docs/compiler-architecture.md, "Serve a language server from the same
//! code").
//!
//! This crate is the protocol and the features: the documents an editor has open,
//! their positions, the checks they ask for and what each request answers. It reads a
//! mod through [`Mods`], which the command line implements with the driver's
//! sessions over the file system, so the editor checks exactly what `patina check`
//! would if every buffer were saved; a browser studio can implement it over its own
//! files.
//!
//! - [`rpc`]: JSON-RPC framing (no protocol crate; spec C-L1).
//! - [`text`]: positions, UTF-16 or UTF-8, and incremental edits.
//! - [`server`]: the state and the dispatch, message batch by message batch.
//! - [`nav`]: what is under the cursor: hover and go to definition.
//! - [`data`]: the same in data and screen files.
//! - [`complete`]: completion and signature help.
//! - [`rename`]: a component, or a component's var, renamed in scripts and screens.
//! - [`tokens`]: semantic tokens: labels dimmed, enum values coloured.
//! - [`convert`]: diagnostics and their fixes as the protocol says them.
//! - [`serve`]: the two threads around a [`server::Server`].

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use patina_db::Analysis;
use patina_sema::Diagnostic;
use serde_json::Value;

pub mod complete;
pub mod convert;
pub mod data;
pub mod nav;
pub mod rename;
pub mod rpc;
pub mod server;
pub mod text;
pub mod tokens;

pub use server::Server;

/// What one check of a mod gave.
pub struct Checked {
    /// Every diagnostic, each naming its file as a path in the mod
    /// (`scripts/quests.pta`, `data/quests/harvest.ron`); one with no file is the
    /// mod's as a whole.
    pub diagnostics: Vec<Diagnostic>,
    /// What a front-end check knew: trees, declarations and typed bodies.
    pub analysis: Option<Arc<Analysis>>,
    /// What the driver had to say besides (a data file it could not read).
    pub notes: Vec<String>,
    /// How long the check took, reading included.
    pub took: Duration,
}

/// The mods an editor's files belong to, and their checks.
pub trait Mods {
    /// What the client said in `initialize` (`initializationOptions`): an engine
    /// checkout, `--with` folders.
    fn configure(&mut self, _options: &Value) {}
    /// The folder of the mod holding `file`: the nearest above it with a
    /// `mod.toml`. `None` for a file in no mod.
    fn mod_of(&mut self, file: &Path) -> Option<PathBuf>;
    /// What the editor holds of `file`, in place of the disk's; `None` gives the
    /// disk's back.
    fn set_buffer(&mut self, file: &Path, text: Option<String>);
    /// Check the mod in `root`: the front end alone, or what `patina check` does
    /// (`full`). An error says why the mod can't be checked at all (no host bundle,
    /// a `mod.toml` with no id).
    fn check(&mut self, root: &Path, full: bool) -> Result<Checked, String>;
    /// `file`'s text as a check reads it: the editor's buffer, else the disk's.
    fn text(&mut self, file: &Path) -> Option<String>;
    /// The version of the mod `module` that the mod in `root` depends on, when its
    /// folder is known [X1].
    fn version_of(&mut self, _root: &Path, _module: &str) -> Option<String> {
        None
    }
    /// The host prelude as source, as the checker of the mod in `root` reads it:
    /// where a definition in the host goes.
    fn prelude(&mut self, _root: &Path) -> Option<patina_backend::PreludeSource> {
        None
    }
    /// The folder of the dependency `module` of the mod in `root`, when it is known:
    /// a definition in a dependency goes to its own files.
    fn folder_of(&mut self, _root: &Path, _module: &str) -> Option<PathBuf> {
        None
    }
    /// A file holding `text` that an editor can open and not change (the host's
    /// prelude, a dependency's surface), named `name`: its path.
    fn keep(&mut self, _name: &str, _text: &str) -> Option<PathBuf> {
        None
    }
    /// Free the compiler's types (`patina_sema::ty::collect`), when this process
    /// allows it: first drop everything that holds them (every session, the host's
    /// prelude). The server has dropped its analyses, and runs no check, while it
    /// asks. Whether it collected.
    fn collect_types(&mut self) -> bool {
        false
    }
    /// Whether `rel`, a `.ron` file of the analysed mod, is one of the host's own data
    /// files, whose hover, definition and completion are the host's (Manifold's block
    /// definitions): the server then asks [`Mods::data_hover`],
    /// [`Mods::data_definition`] and [`Mods::data_completion`] in place of reading it
    /// as a data kind's file. None is, by default.
    fn data_file_is_own(&mut self, _a: &Analysis, _rel: &str) -> bool {
        false
    }
    /// The hover at `offset` in the host's own data file `rel` holding `text`.
    fn data_hover(
        &mut self,
        _a: &Analysis,
        _rel: &str,
        _text: &str,
        _offset: u32,
    ) -> Option<nav::Hover> {
        None
    }
    /// The definition of what stands at `offset` in the host's own data file `rel`.
    fn data_definition(
        &mut self,
        _a: &Analysis,
        _rel: &str,
        _text: &str,
        _offset: u32,
    ) -> Option<nav::Place> {
        None
    }
    /// What may be typed at `offset` in the host's own data file `rel`: where the word
    /// being typed starts, and the items.
    fn data_completion(
        &mut self,
        _a: &Analysis,
        _rel: &str,
        _text: &str,
        _offset: u32,
    ) -> Option<(u32, Vec<complete::Item>)> {
        None
    }
    /// The members a value of the keyed data type `key` offers after a `.`
    /// (`patina_sema::Ty::Keyed`: Manifold's block read as a kind offers its
    /// definition's properties), beside what the core offers for it.
    fn keyed_members(&mut self, _a: &Analysis, _key: &str) -> Vec<complete::Item> {
        Vec::new()
    }
}

/// What the reader thread hands the server.
enum Input {
    Message(Value),
    /// A frame that is not JSON: answered with a parse error, and the stream goes on.
    NotJson(String),
    /// The stream can't be read any more (its framing is lost, or it ended).
    Broken(String),
}

/// Serve over `input` and `output` until the client says `exit` or the input ends.
/// A reader thread takes frames off `input`; this thread owns every document and
/// check and is the only writer. Run it on a thread with the compiler's stack
/// (`patina::driver::BUILD_STACK`). Returns the exit code: 0 after `shutdown`, else 1
/// (LSP, "exit").
pub fn serve(
    input: impl BufRead + Send + 'static,
    mut output: impl Write,
    mods: Box<dyn Mods>,
) -> i32 {
    let (tx, rx) = mpsc::channel::<Input>();
    let reader = std::thread::Builder::new()
        .name("patina-lsp-read".into())
        .spawn(move || {
            let mut input = input;
            loop {
                let msg = match rpc::read_frame(&mut input) {
                    Ok(Some(f)) => match serde_json::from_slice::<Value>(&f) {
                        Ok(v) => Input::Message(v),
                        Err(e) => Input::NotJson(e.to_string()),
                    },
                    Ok(None) => Input::Broken("the input ended".into()),
                    Err(e) => Input::Broken(format!("the input could not be read: {e}")),
                };
                let last = matches!(msg, Input::Broken(_));
                if tx.send(msg).is_err() || last {
                    break;
                }
            }
        });
    if reader.is_err() {
        return 1;
    }
    let mut server = Server::new(mods);
    loop {
        // Everything already waiting is one batch: edits typed while a check ran
        // are applied together and checked once (spec, "Latest wins"). With nothing
        // waiting, the full checks that follow edits run.
        let first = if server.has_idle_work() {
            match rx.try_recv() {
                Ok(m) => m,
                Err(mpsc::TryRecvError::Empty) => {
                    for out in server.idle() {
                        if rpc::write_frame(&mut output, &out).is_err() {
                            return 1;
                        }
                    }
                    continue;
                }
                Err(mpsc::TryRecvError::Disconnected) => return server.exit_code(),
            }
        } else {
            match rx.recv() {
                Ok(m) => m,
                Err(_) => return server.exit_code(),
            }
        };
        let mut batch = vec![first];
        while let Ok(m) = rx.try_recv() {
            batch.push(m);
        }
        let mut broken = None;
        let mut messages = Vec::with_capacity(batch.len());
        let mut answers = Vec::new();
        for m in batch {
            match m {
                Input::Message(v) => messages.push(v),
                Input::NotJson(why) => answers.push(rpc::error(
                    &Value::Null,
                    rpc::code::PARSE_ERROR,
                    &format!("a message that is not JSON: {why}"),
                )),
                Input::Broken(why) => broken = Some(why),
            }
        }
        answers.extend(server.handle(messages));
        for out in answers {
            if rpc::write_frame(&mut output, &out).is_err() {
                return 1;
            }
        }
        if server.exited() {
            return server.exit_code();
        }
        if let Some(why) = broken {
            if why != "the input ended" {
                eprintln!("patina lsp: {why}");
            }
            return server.exit_code();
        }
    }
}
