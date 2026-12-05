//! Shared by the `review_sema_*` tests: a mod built from strings through every stage,
//! against Manifold's real host bundle (the engine checkout linked at `engine/`, or
//! `PATINA_MANIFOLD_ENGINE`). Fails without an engine.
#![allow(dead_code)]

use patina_db::{Build, Db};
use patina_sema::{Assets, Diagnostic};
use patina_syntax::LineIndex;

#[path = "../review_driver_support/engine.rs"]
mod engine;
#[allow(unused_imports)]
pub use engine::{backend, engine, root};

pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

pub fn assets() -> Assets {
    let mut a = Assets::parse(&read("examples/assets.txt"));
    engine::add_base_sockets(&mut a);
    // And the engine's blocks, as the driver adds them [rung 16].
    patina_manifold::assets::add_engine(&mut a, &engine::engine_content());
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

/// The base library checkout: `PATINA_MANIFOLD_BASE`, else the `base/` link at the
/// top of this repository.
pub fn base_checkout() -> std::path::PathBuf {
    let dir = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    assert!(
        dir.join("base-logic/mod.toml").is_file(),
        "no base library at {}: link a manifold-base checkout there (`ln -s <checkout> base`) \
         or set PATINA_MANIFOLD_BASE",
        dir.display()
    );
    dir
}

/// [`build`], on the base packs `packs` as the ladder builds a folder on base
/// [ladder-on-base]: their data among the assets, as a build reads a dependency's, and
/// the `pub` surface of each with code (its committed `.patina/interface.pta`).
pub fn build_on(files: &[(&str, &str)], packs: &[&str]) -> Option<Out> {
    let backend = backend()?;
    let (a, surfaces) = on_base(packs);
    let mut db = Db::new(backend);
    db.set_assets(a);
    db.set_uses(vec!["entity.others".to_string()]);
    db.set_interfaces(surfaces);
    for (path, text) in files {
        db.set_file(path, text.to_string());
    }
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

/// What a mod on the base packs `packs` is built with: the corpus's catalog with their
/// data (as a build reads a dependency's) and the engine's content, and the `pub`
/// surface of each with code (its committed `.patina/interface.pta`) [ladder-on-base].
pub fn on_base(packs: &[&str]) -> (Assets, Vec<patina_sema::Interface>) {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for e in read.flatten() {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    let base = base_checkout();
    let mut a = Assets::parse(&read("examples/assets.txt"));
    let mut surfaces = Vec::new();
    for pack in packs {
        let dir = base.join(pack);
        let mut data = Vec::new();
        walk(&dir.join("data"), &mut data);
        data.sort();
        for p in data
            .iter()
            .filter(|p| p.extension().is_some_and(|x| x == "ron"))
        {
            let rel = p
                .strip_prefix(&dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            patina_manifold::assets::add_data_file(
                &mut a,
                &rel,
                &std::fs::read_to_string(p).unwrap(),
            );
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("assets.txt")) {
            patina_manifold::assets::add_listed(&mut a, &text);
        }
        if let Ok(text) = std::fs::read_to_string(dir.join(".patina/interface.pta")) {
            let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
            let namespace = toml.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("namespace")
                    .and_then(|r| r.trim().strip_prefix('='))
                    .map(|v| v.trim().trim_matches('"').to_string())
            });
            surfaces.push(patina_sema::Interface {
                module: pack.to_string(),
                text,
                namespace,
            });
        }
    }
    patina_manifold::assets::add_engine(&mut a, &engine::engine_content());
    patina_manifold::assets::finish(&mut a);
    (a, surfaces)
}

/// Build `src` as `scripts/p.pta` beside [`SHARED`].
pub fn probe(src: &str) -> Option<Out> {
    build(&[("scripts/shared.pta", SHARED), ("scripts/p.pta", src)])
}

/// Build `src` alone.
pub fn alone(src: &str) -> Option<Out> {
    build(&[("scripts/p.pta", src)])
}
