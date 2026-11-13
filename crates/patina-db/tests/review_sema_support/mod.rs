//! Shared by the `review_sema_*` tests: a mod built from strings through every stage,
//! against Manifold's real host bundle (the engine checkout linked at `engine/`, or
//! `PATINA_MANIFOLD_ENGINE`). Skipped when no engine is linked.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic};
use patina_syntax::LineIndex;

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn backend() -> Option<Arc<Backend>> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("engine"));
    if !engine
        .join("crates/manifold-wasm-abi/wit/host.json")
        .exists()
    {
        eprintln!("no engine linked; skipped");
        return None;
    }
    let bundle = HostBundle::read_manifold_checkout(&engine).expect("the host bundle");
    Some(Arc::new(Backend::new(bundle).expect("the backend")))
}

pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

pub fn assets() -> Assets {
    let mut a = Assets::parse(&read("examples/assets.txt"));
    patina_manifold::assets::finish(&mut a);
    a
}

/// What the reviewers' probes share: two enums and a component with a function that
/// can fail, one that gives a distance, one that changes state and two that wait.
pub const SHARED: &str = "enum Oops { bad, worse }
enum Phase { waiting, playing, done }

component Lib {
    var total = 0
    pub fn risky(n: int) -> int fails Oops {
        if n < 0 { fail .bad }
        return n
    }
    pub fn reach() -> distance fails Oops {
        return 5m
    }
    pub fn bump() {
        total += 1
    }
    pub fn slow() {
        wait 1s
    }
    pub fn slow_n(n: int) -> int {
        wait 1s
        return n
    }
}
";

/// A diagnostic as a test reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub file: String,
    pub line: u32,
    pub token: String,
    pub code: &'static str,
    pub message: String,
    pub help: String,
    pub fix: String,
}

pub struct Out {
    pub db: Db,
    pub build: Build,
}

impl Out {
    fn seen(&self, d: &Diagnostic) -> Seen {
        let text = self.db.file(&d.file).unwrap_or("");
        let at = LineIndex::new(text).line_col(d.range.start);
        Seen {
            file: d.file.clone(),
            line: at.line,
            token: text
                .get(d.range.start as usize..d.range.end as usize)
                .unwrap_or("")
                .to_string(),
            code: d.code,
            message: d.message.clone(),
            help: d.help.clone().unwrap_or_default(),
            fix: d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
        }
    }

    /// Every error, in order.
    pub fn errors(&self) -> Vec<Seen> {
        self.build
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| self.seen(d))
            .collect()
    }

    /// The errors' codes, in order.
    pub fn codes(&self) -> Vec<&'static str> {
        self.errors().iter().map(|e| e.code).collect()
    }

    /// The one error the build has.
    pub fn only(&self) -> Seen {
        let e = self.errors();
        assert_eq!(e.len(), 1, "one error wanted: {e:#?}");
        e[0].clone()
    }

    /// The build links, with no error.
    pub fn clean(&self) -> &Self {
        let e = self.errors();
        assert!(e.is_empty(), "no error wanted: {e:#?}");
        assert!(self.build.linked.is_some(), "it links");
        self
    }

    /// One function's lowered code, as `--emit pir` prints it.
    pub fn pir(&self, name: &str) -> String {
        let linked = self.build.linked.as_ref().expect("it links");
        let f = linked
            .pir
            .functions
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no function `{name}`"));
        patina_ir::print::function(f)
    }

    /// The first error's fix applied to its file.
    pub fn fixed(&self) -> String {
        let d = self
            .build
            .diagnostics
            .iter()
            .find(|d| d.is_error() && !d.fixes.is_empty())
            .expect("an error with a fix");
        let mut out = self.db.file(&d.file).unwrap().to_string();
        for e in d.fixes[0].edits.iter().rev() {
            out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
        }
        out
    }
}

/// Build the mod `game` from `files` (path, text).
pub fn build(files: &[(&str, &str)]) -> Option<Out> {
    let backend = backend()?;
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_uses(vec!["entity.others".to_string()]);
    for (path, text) in files {
        db.set_file(path, text.to_string());
    }
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

/// Build `src` as `scripts/p.pta` beside [`SHARED`].
pub fn probe(src: &str) -> Option<Out> {
    build(&[("scripts/shared.pta", SHARED), ("scripts/p.pta", src)])
}

/// Build `src` alone.
pub fn alone(src: &str) -> Option<Out> {
    build(&[("scripts/p.pta", src)])
}
