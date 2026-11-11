//! The conformance ladder (docs/compiler-architecture.md, "Test strategy"): how far
//! the compiler gets through the example corpus, rung by rung. The pass counts are
//! the compiler's progress bar; a rung's count only goes up.
//!
//! Each example folder is one mod: its scripts are compiled together, against the
//! host prelude and the assets the corpus assumes (`examples/assets.txt`), through the
//! same database a build uses.
//!
//! 1. **parses**: a script has no syntax errors in the tree parser;
//! 2. **checks**: it has no errors in resolution and checking, in its folder's mod;
//! 3. **mistakes**: a deliberate mistake, put in its folder's mod in place of the
//!    script declaring the same components, gives its first error on the expected line
//!    and covering the expected token;
//! 4. **compiles**: a script whose folder's mod checks also links into a component.
//!
//! Rungs 2 to 4 need the host bundle: an engine linked at `engine/`.
//!
//! A folder whose scripts use the base library's Scoreboard or Sides is compiled
//! with the stand-ins the test mods carry (`tests/mods/patina-koth/scripts/
//! scoreboard.pta`), and one that uses its Cooldown or Effects with those of
//! `tests/mods/patina-frost/scripts/`, and one that pulls with `motion.pull` with
//! `tests/mods/patina-grapple/scripts/pull.pta`, as the assets come from `examples/assets.txt`:
//! the base library is written in Patina and isn't written yet. A script that declares a component
//! another script of its folder declares too is an alternative (03's `nowait.pta`
//! beside `king_of_the_hill.pta`): it is built in a mod of its own, as a mistake is.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic};
use patina_syntax::{LineIndex, ast, parse_file};

#[derive(Default)]
struct Rung {
    pass: Vec<String>,
    fail: Vec<(String, String)>,
}

fn json_field(json: &str, key: &str) -> Option<String> {
    let start = json.find(&format!("\"{key}\""))?;
    let rest = &json[start + key.len() + 2..];
    let rest = rest[rest.find(':')? + 1..].trim_start();
    if let Some(s) = rest.strip_prefix('"') {
        Some(s[..s.find('"')?].to_string())
    } else {
        Some(rest.split([',', '\n', '}']).next()?.trim().to_string())
    }
}

/// The component names a script declares.
fn components_of(src: &str) -> Vec<String> {
    let parse = parse_file(src);
    ast::SourceFile::cast(&parse.tree)
        .map(|sf| {
            sf.components()
                .filter_map(|c| c.name().map(|n| n.text.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// Build a mod of `scripts` (path in the mod, text), with the base library's
/// stand-ins when they name what the stand-ins give.
fn build(backend: &Arc<Backend>, assets: &Assets, scripts: &[(String, String)]) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets.clone());
    for (path, text) in scripts {
        db.set_file(path, text.clone());
    }
    let wants_base = scripts
        .iter()
        .any(|(_, t)| t.contains("Scoreboard") || t.contains("Sides"));
    if wants_base && let Some(standins) = STANDINS.with(|s| s.borrow().clone()) {
        db.set_file("scripts/base__scoreboard.pta", standins);
    }
    for (name, text) in FROST_STANDINS.with(|s| s.borrow().clone()) {
        let component = if name == "cooldown" {
            "Cooldown"
        } else {
            "Effects"
        };
        let declares = scripts
            .iter()
            .any(|(_, t)| t.contains(&format!("component {component}")));
        if !declares && scripts.iter().any(|(_, t)| t.contains(component)) {
            db.set_file(&format!("scripts/base__{name}.pta"), text);
        }
    }
    let wants_pull = scripts
        .iter()
        .any(|(_, t)| t.contains("motion.pull") && !t.contains("struct Pull"));
    if wants_pull && let Some(pull) = PULL_STANDIN.with(|s| s.borrow().clone()) {
        db.set_file("scripts/base__pull.pta", pull);
    }
    db.build("ladder", &Default::default())
}

thread_local! {
    /// The base library's stand-ins, read once.
    static STANDINS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Its Cooldown and Effects stand-ins, by name.
    static FROST_STANDINS: std::cell::RefCell<Vec<(String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Its Pull motion and `Motions.pull` shortcut.
    static PULL_STANDIN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The scripts of `texts` a mod built for script `i` holds: it and the ones that
/// declare none of its components.
fn mod_for(texts: &[(String, String)], i: usize) -> Vec<(String, String)> {
    let declares = components_of(&texts[i].1);
    texts
        .iter()
        .enumerate()
        .filter(|(k, (_, t))| {
            *k == i || {
                let other = components_of(t);
                other.is_empty() || !other.iter().any(|c| declares.contains(c))
            }
        })
        .map(|(_, x)| x.clone())
        .collect()
}

fn first_error_in<'d>(diags: &'d [Diagnostic], file: &str) -> Option<&'d Diagnostic> {
    diags.iter().find(|d| d.is_error() && d.file == file)
}

pub fn run(root: &Path, files: &[PathBuf]) -> String {
    let rel = |p: &Path| {
        p.strip_prefix(root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let mut parses = Rung::default();
    let mut checks = Rung::default();
    let mut mistakes = Rung::default();
    let mut compiles = Rung::default();
    let engine = root.join("engine");
    let backend = engine
        .join("crates/manifold-wasm-abi/wit/host.json")
        .exists()
        .then(|| patina_host::HostBundle::read_manifold_checkout(&engine).ok())
        .flatten()
        .and_then(|b| Backend::new(b).ok())
        .map(Arc::new);
    let assets = Assets::parse(
        &std::fs::read_to_string(root.join("examples/assets.txt")).unwrap_or_default(),
    );
    STANDINS.with(|s| {
        *s.borrow_mut() =
            std::fs::read_to_string(root.join("tests/mods/patina-koth/scripts/scoreboard.pta")).ok()
    });
    FROST_STANDINS.with(|s| {
        *s.borrow_mut() = ["cooldown", "effects"]
            .iter()
            .filter_map(|n| {
                std::fs::read_to_string(
                    root.join(format!("tests/mods/patina-frost/scripts/{n}.pta")),
                )
                .ok()
                .map(|t| (n.to_string(), t))
            })
            .collect()
    });
    PULL_STANDIN.with(|s| {
        *s.borrow_mut() =
            std::fs::read_to_string(root.join("tests/mods/patina-grapple/scripts/pull.pta")).ok()
    });

    // Example folders: their scripts, and their mistakes.
    let mut folders: BTreeMap<PathBuf, (Vec<PathBuf>, Vec<PathBuf>)> = BTreeMap::new();
    for path in files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "pta"))
        .filter(|p| !rel(p).contains("/decisions/"))
    {
        let in_mistakes = path
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|n| n == "mistakes");
        let folder = if in_mistakes {
            path.parent().and_then(Path::parent)
        } else {
            path.parent()
        }
        .unwrap_or(root)
        .to_path_buf();
        let entry = folders.entry(folder).or_default();
        if in_mistakes {
            entry.1.push(path.clone());
        } else {
            entry.0.push(path.clone());
        }
    }

    for (scripts, mistake_files) in folders.values() {
        let texts: Vec<(String, String)> = scripts
            .iter()
            .map(|p| {
                let name = p.file_name().unwrap().to_string_lossy();
                (
                    format!("scripts/{name}"),
                    std::fs::read_to_string(p).unwrap_or_default(),
                )
            })
            .collect();
        // Rung 1, per script.
        let mut parsed_all = true;
        for (path, (_, src)) in scripts.iter().zip(&texts) {
            let name = rel(path);
            let parse = parse_file(src);
            match parse.errors.first() {
                Some(e) => {
                    parsed_all = false;
                    let at = LineIndex::new(src).line_col(e.range.start);
                    parses
                        .fail
                        .push((name, format!("{}:{} {}", at.line, at.col, e.message)));
                }
                None => parses.pass.push(name),
            }
        }
        let Some(backend) = &backend else {
            continue;
        };
        // Rungs 2 and 4: the folder as one mod, or, where scripts are alternatives,
        // each in a mod of its own.
        let whole = build(backend, &assets, &texts);
        for (i, (path, (mod_path, src))) in scripts.iter().zip(&texts).enumerate() {
            let name = rel(path);
            let alone = mod_for(&texts, i);
            let built = if alone.len() == texts.len() {
                None
            } else {
                Some(build(backend, &assets, &alone))
            };
            let built = built.as_ref().unwrap_or(&whole);
            if !parse_file(src).errors.is_empty() {
                checks.fail.push((name, "does not parse yet".into()));
                continue;
            }
            match first_error_in(&built.diagnostics, mod_path) {
                Some(d) => {
                    let at = LineIndex::new(src).line_col(d.range.start);
                    checks.fail.push((
                        name.clone(),
                        format!("{}:{} {}", at.line, at.col, d.message),
                    ));
                    continue;
                }
                None => checks.pass.push(name.clone()),
            }
            if !parsed_all {
                continue;
            }
            if built.linked.is_some() {
                compiles.pass.push(name);
            } else {
                compiles.fail.push((
                    name,
                    built
                        .diagnostics
                        .iter()
                        .find(|d| d.is_error())
                        .map(|d| format!("{}: {}", d.file, d.message))
                        .unwrap_or_default(),
                ));
            }
        }
        // Rung 3: each mistake in its folder's mod, in place of its script.
        for m in mistake_files {
            let name = rel(m);
            let src = std::fs::read_to_string(m).unwrap_or_default();
            let expect =
                std::fs::read_to_string(m.with_extension("expect.json")).unwrap_or_default();
            let line: u32 = json_field(&expect, "line")
                .and_then(|l| l.parse().ok())
                .unwrap_or(0);
            let token = json_field(&expect, "token").unwrap_or_default();
            let declares = components_of(&src);
            let mut mod_texts: Vec<(String, String)> = texts
                .iter()
                .filter(|(_, t)| {
                    let other = components_of(t);
                    other.is_empty() || !other.iter().any(|c| declares.contains(c))
                })
                .cloned()
                .collect();
            let path = "scripts/mistake.pta".to_string();
            mod_texts.push((path.clone(), src.clone()));
            let built = build(backend, &assets, &mod_texts);
            match first_error_in(&built.diagnostics, &path) {
                Some(d) => {
                    let at = LineIndex::new(&src).line_col(d.range.start);
                    let covered =
                        &src[d.range.start as usize..d.range.end.min(src.len() as u32) as usize];
                    if at.line == line
                        && (covered.contains(&token)
                            || token.contains(covered) && !covered.is_empty())
                    {
                        mistakes.pass.push(name);
                    } else {
                        mistakes.fail.push((
                            name,
                            format!(
                                "wanted line {line} `{token}`; got {}:{} {}",
                                at.line, at.col, d.message
                            ),
                        ));
                    }
                }
                None => mistakes
                    .fail
                    .push((name, format!("wanted line {line} `{token}`; no error"))),
            }
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "# Conformance ladder\n");
    let _ = writeln!(
        out,
        "Generated by `cargo run -p patina-corpus -- --ladder`; do not edit. How far the compiler \
         gets through `examples/scripts`, rung by rung (docs/compiler-architecture.md, \"Test \
         strategy\"). Each example folder is compiled as one mod, against the assets in \
         `examples/assets.txt`. A rung's count only goes up.\n"
    );
    let _ = writeln!(out, "| Rung | Passing |\n|---|---|");
    let total = |r: &Rung| r.pass.len() + r.fail.len();
    let _ = writeln!(
        out,
        "| 1. parses (tree parser) | {} of {} |",
        parses.pass.len(),
        total(&parses)
    );
    if backend.is_some() {
        let _ = writeln!(
            out,
            "| 2. checks with no errors | {} of {} |",
            checks.pass.len(),
            total(&checks)
        );
        let _ = writeln!(
            out,
            "| 3. mistakes: expected first error | {} of {} |",
            mistakes.pass.len(),
            total(&mistakes)
        );
        let _ = writeln!(
            out,
            "| 4. compiles to a component | {} of {} |",
            compiles.pass.len(),
            total(&checks)
        );
    } else {
        let _ = writeln!(out, "| 2.-4. | (no engine linked) |");
    }
    for (title, rung) in [
        ("parses", &parses),
        ("checks", &checks),
        ("mistakes", &mistakes),
        ("compiles", &compiles),
    ] {
        if rung.pass.is_empty() && rung.fail.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n## {title}\n");
        for p in &rung.pass {
            let _ = writeln!(out, "- pass: `{p}`");
        }
        for (f, why) in &rung.fail {
            let _ = writeln!(out, "- `{f}`: {why}");
        }
    }
    out
}
