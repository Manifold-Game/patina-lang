//! The conformance ladder (docs/compiler-architecture.md, "Test strategy"): how far
//! the compiler gets through the example corpus, rung by rung. The pass counts are
//! the compiler's progress bar; a rung's count only goes up, and
//! [`compare`] (`--ladder --check`, and the crate's test) is what holds it to that.
//!
//! Each example folder is one mod: its scripts are compiled together, against the
//! host prelude and the assets the corpus assumes (`examples/assets.txt`), through the
//! same database a build uses.
//!
//! 1. **parses**: a script has no syntax errors in the tree parser;
//! 2. **checks**: it has no errors in resolution and checking, in its folder's mod;
//! 3. **mistakes**: a deliberate mistake, put in its folder's mod in place of the
//!    script declaring the same components, gives its first error exactly as its
//!    `.expect.json` says: the line, the token and the message. A help or a fix that
//!    differs is noted beside the pass, not counted;
//! 4. **compiles**: a script whose folder's mod checks also links into a component.
//!
//! Rungs 2 to 4 need the host bundle: an engine checkout. Without one the ladder
//! does not run, unless it is asked for rung 1 alone ([`run`] with no engine).
//!
//! A folder whose scripts use the base library's Scoreboard or Sides is compiled
//! with the stand-ins the test mods carry (`tests/mods/patina-koth/scripts/
//! scoreboard.pta`), and one that uses its Cooldown or Effects with those of
//! `tests/mods/patina-frost/scripts/`, and one that pulls with `motion.pull` with
//! `tests/mods/patina-grapple/scripts/pull.pta`, as the assets come from `examples/assets.txt`:
//! the base library is written in Patina and isn't written yet. The report names the
//! stand-ins each folder was built with. A script that declares a component
//! another script of its folder declares too is an alternative (03's `nowait.pta`
//! beside `king_of_the_hill.pta`): it is built in a mod of its own, as a mistake is.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic};
use patina_syntax::{LineIndex, ast, parse_file};

/// One rung: the entries that pass (with a note, if there is one to make) and the
/// ones that don't, with why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rung {
    pub pass: Vec<(String, Option<String>)>,
    pub fail: Vec<(String, String)>,
}

impl Rung {
    fn total(&self) -> usize {
        self.pass.len() + self.fail.len()
    }
}

/// The ladder, climbed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ladder {
    pub parses: Rung,
    pub checks: Rung,
    pub mistakes: Rung,
    pub compiles: Rung,
    /// Rungs 2 to 4 ran: there was an engine.
    pub engine: bool,
    /// The stand-ins each example folder was built with, by folder.
    pub standins: BTreeMap<String, BTreeSet<String>>,
}

/// A string field of a flat JSON object, its escapes read; or a number as text.
pub fn json_field(json: &str, key: &str) -> Option<String> {
    let start = json.find(&format!("\"{key}\""))?;
    let rest = &json[start + key.len() + 2..];
    let rest = rest[rest.find(':')? + 1..].trim_start();
    let Some(text) = rest.strip_prefix('"') else {
        return Some(rest.split([',', '\n', '}']).next()?.trim().to_string());
    };
    let mut out = String::new();
    let mut chars = text.chars();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
}

/// What a mistake's `.expect.json` says its first error is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expected {
    pub line: u32,
    pub token: String,
    pub message: String,
    pub help: String,
    pub fix: String,
}

impl Expected {
    pub fn read(json: &str) -> Self {
        let field = |key| json_field(json, key).unwrap_or_default();
        Expected {
            line: field("line").parse().unwrap_or(0),
            token: field("token"),
            message: field("message"),
            help: field("help"),
            fix: field("fix"),
        }
    }
}

/// Whether the error a mistake got is the one it was designed to get: the line, the
/// token and the message, exactly. `Ok` holds a note when only the help or the fix
/// differs; `Err` says what differs.
pub fn mistake_matches(want: &Expected, got: &Expected) -> Result<Option<String>, String> {
    if (want.line, &want.token, &want.message) != (got.line, &got.token, &got.message) {
        return Err(format!(
            "wanted line {} `{}`: {}; got line {} `{}`: {}",
            want.line, want.token, want.message, got.line, got.token, got.message
        ));
    }
    let differs: Vec<&str> = [
        (want.help != got.help).then_some("help"),
        (want.fix != got.fix).then_some("fix"),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok((!differs.is_empty()).then(|| format!("{} differs", differs.join(" and "))))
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

/// The base library's stand-ins, read once.
#[derive(Default)]
struct Standins {
    /// Scoreboard and Sides.
    scoreboard: Option<String>,
    /// Cooldown and Effects, by name.
    frost: Vec<(String, String)>,
    /// The Pull motion and `Motions.pull` shortcut.
    pull: Option<String>,
}

const SCOREBOARD: &str = "tests/mods/patina-koth/scripts/scoreboard.pta";
const PULL: &str = "tests/mods/patina-grapple/scripts/pull.pta";

fn frost_standin(name: &str) -> String {
    format!("tests/mods/patina-frost/scripts/{name}.pta")
}

impl Standins {
    fn read(root: &Path) -> Self {
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).ok();
        Standins {
            scoreboard: read(SCOREBOARD),
            frost: ["cooldown", "effects"]
                .iter()
                .filter_map(|n| read(&frost_standin(n)).map(|t| (n.to_string(), t)))
                .collect(),
            pull: read(PULL),
        }
    }
}

/// Build a mod of `scripts` (path in the mod, text), with the base library's
/// stand-ins when they name what the stand-ins give. Also the stand-ins used.
fn build(
    backend: &Arc<Backend>,
    assets: &Assets,
    standins: &Standins,
    scripts: &[(String, String)],
) -> (Build, BTreeSet<String>) {
    let mut db = Db::new(Arc::clone(backend));
    let mut used = BTreeSet::new();
    db.set_assets(assets.clone());
    for (path, text) in scripts {
        db.set_file(path, text.clone());
    }
    let wants_base = scripts
        .iter()
        .any(|(_, t)| t.contains("Scoreboard") || t.contains("Sides"));
    if wants_base && let Some(text) = &standins.scoreboard {
        db.set_file("scripts/base__scoreboard.pta", text.clone());
        used.insert(SCOREBOARD.to_string());
    }
    for (name, text) in &standins.frost {
        let component = if name == "cooldown" {
            "Cooldown"
        } else {
            "Effects"
        };
        let declares = scripts
            .iter()
            .any(|(_, t)| t.contains(&format!("component {component}")));
        if !declares && scripts.iter().any(|(_, t)| t.contains(component)) {
            db.set_file(&format!("scripts/base__{name}.pta"), text.clone());
            used.insert(frost_standin(name));
        }
    }
    let wants_pull = scripts
        .iter()
        .any(|(_, t)| t.contains("motion.pull") && !t.contains("struct Pull"));
    if wants_pull && let Some(text) = &standins.pull {
        db.set_file("scripts/base__pull.pta", text.clone());
        used.insert(PULL.to_string());
    }
    (db.build("ladder", &Default::default()), used)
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

/// The host bundle of the engine checkout at `engine`.
pub fn backend(engine: &Path) -> Result<Arc<Backend>, String> {
    let bundle = patina_host::HostBundle::read_manifold_checkout(engine)?;
    Ok(Arc::new(Backend::new(bundle)?))
}

/// Climb the ladder over `files` (everything under `root/examples`). With no
/// `backend`, rung 1 alone.
pub fn run(root: &Path, files: &[PathBuf], backend: Option<&Arc<Backend>>) -> Ladder {
    let rel = |p: &Path| {
        p.strip_prefix(root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let mut ladder = Ladder {
        engine: backend.is_some(),
        ..Default::default()
    };
    let assets = Assets::parse(
        &std::fs::read_to_string(root.join("examples/assets.txt")).unwrap_or_default(),
    );
    let standins = Standins::read(root);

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

    for (folder, (scripts, mistake_files)) in &folders {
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
                    ladder
                        .parses
                        .fail
                        .push((name, format!("{}:{} {}", at.line, at.col, e.message)));
                }
                None => ladder.parses.pass.push((name, None)),
            }
        }
        let Some(backend) = backend else {
            continue;
        };
        let mut used: BTreeSet<String> = BTreeSet::new();
        // Rungs 2 and 4: the folder as one mod, or, where scripts are alternatives,
        // each in a mod of its own.
        let (whole, with) = build(backend, &assets, &standins, &texts);
        used.extend(with);
        for (i, (path, (mod_path, src))) in scripts.iter().zip(&texts).enumerate() {
            let name = rel(path);
            let alone = mod_for(&texts, i);
            let built = if alone.len() == texts.len() {
                None
            } else {
                let (built, with) = build(backend, &assets, &standins, &alone);
                used.extend(with);
                Some(built)
            };
            let built = built.as_ref().unwrap_or(&whole);
            if !parse_file(src).errors.is_empty() {
                ladder.checks.fail.push((name, "does not parse yet".into()));
                continue;
            }
            match first_error_in(&built.diagnostics, mod_path) {
                Some(d) => {
                    let at = LineIndex::new(src).line_col(d.range.start);
                    ladder.checks.fail.push((
                        name.clone(),
                        format!("{}:{} {}", at.line, at.col, d.message),
                    ));
                    continue;
                }
                None => ladder.checks.pass.push((name.clone(), None)),
            }
            if !parsed_all {
                continue;
            }
            if built.linked.is_some() {
                ladder.compiles.pass.push((name, None));
            } else {
                ladder.compiles.fail.push((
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
            let want = Expected::read(
                &std::fs::read_to_string(m.with_extension("expect.json")).unwrap_or_default(),
            );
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
            let (built, with) = build(backend, &assets, &standins, &mod_texts);
            used.extend(with);
            let Some(d) = first_error_in(&built.diagnostics, &path) else {
                ladder.mistakes.fail.push((
                    name,
                    format!(
                        "wanted line {} `{}`: {}; no error",
                        want.line, want.token, want.message
                    ),
                ));
                continue;
            };
            let got = Expected {
                line: LineIndex::new(&src).line_col(d.range.start).line,
                token: src
                    .get(d.range.start as usize..d.range.end.min(src.len() as u32) as usize)
                    .unwrap_or("")
                    .to_string(),
                message: d.message.clone(),
                help: d.help.clone().unwrap_or_default(),
                fix: d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
            };
            match mistake_matches(&want, &got) {
                Ok(note) => ladder.mistakes.pass.push((name, note)),
                Err(why) => ladder.mistakes.fail.push((name, why)),
            }
        }
        if !used.is_empty() {
            ladder.standins.insert(rel(folder), used);
        }
    }
    ladder
}

/// The rungs with their titles in the report, in order.
const RUNGS: [(&str, &str); 4] = [
    ("parses", "1. parses (tree parser)"),
    ("checks", "2. checks with no errors"),
    ("mistakes", "3. mistakes: expected first error"),
    ("compiles", "4. compiles to a component"),
];

impl Ladder {
    fn rung(&self, name: &str) -> &Rung {
        match name {
            "parses" => &self.parses,
            "checks" => &self.checks,
            "mistakes" => &self.mistakes,
            _ => &self.compiles,
        }
    }

    /// The four counts, `14 / 9 / 16 / 7`.
    pub fn counts(&self) -> String {
        RUNGS
            .iter()
            .map(|(name, _)| self.rung(name).pass.len().to_string())
            .collect::<Vec<_>>()
            .join(" / ")
    }

    /// The ladder as `docs/ladder.md` holds it.
    pub fn report(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Conformance ladder\n");
        let _ = writeln!(
            out,
            "Generated by `cargo run -p patina-corpus -- --ladder`; do not edit. How far the compiler \
             gets through `examples/scripts`, rung by rung (docs/compiler-architecture.md, \"Test \
             strategy\"). Each example folder is compiled as one mod, against the assets in \
             `examples/assets.txt`. A rung's count only goes up: `cargo run -p patina-corpus -- \
             --ladder --check` (and `cargo test -p patina-corpus`) fails when a count is lower \
             than this file's, or when an entry that passes here no longer does. A mistake passes \
             when its first error has the line, the token and the message its `.expect.json` \
             says, exactly.\n"
        );
        let _ = writeln!(out, "| Rung | Passing |\n|---|---|");
        for (name, title) in RUNGS {
            let rung = self.rung(name);
            // A script compiles or not out of those that could be checked.
            let total = if name == "compiles" {
                self.checks.total()
            } else {
                rung.total()
            };
            if name == "parses" || self.engine {
                let _ = writeln!(out, "| {title} | {} of {total} |", rung.pass.len());
            }
        }
        if !self.engine {
            let _ = writeln!(out, "| 2.-4. | (not run: no engine) |");
        }
        for (name, _) in RUNGS {
            let rung = self.rung(name);
            if rung.total() == 0 {
                continue;
            }
            let _ = writeln!(out, "\n## {name}\n");
            for (p, note) in &rung.pass {
                match note {
                    Some(note) => {
                        let _ = writeln!(out, "- pass: `{p}` ({note})");
                    }
                    None => {
                        let _ = writeln!(out, "- pass: `{p}`");
                    }
                }
            }
            for (f, why) in &rung.fail {
                let _ = writeln!(out, "- `{f}`: {why}");
            }
        }
        if !self.standins.is_empty() {
            let _ = writeln!(out, "\n## stand-ins\n");
            let _ = writeln!(
                out,
                "The base library is not written yet. These folders were built with stand-ins \
                 for it from the test mods, so their passes on rungs 2 to 4 are passes with \
                 those files:\n"
            );
            for (folder, files) in &self.standins {
                let list: Vec<String> = files.iter().map(|f| format!("`{f}`")).collect();
                let _ = writeln!(out, "- `{folder}`: {}", list.join(", "));
            }
        }
        out
    }
}

/// What a report says of each rung: its entries that pass, and why the others don't.
fn read_report(report: &str) -> BTreeMap<String, (BTreeSet<String>, BTreeMap<String, String>)> {
    let mut out: BTreeMap<String, (BTreeSet<String>, BTreeMap<String, String>)> = BTreeMap::new();
    let mut rung: Option<String> = None;
    for line in report.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            rung = RUNGS
                .iter()
                .any(|(name, _)| *name == title)
                .then(|| title.to_string());
            continue;
        }
        let Some(rung) = &rung else { continue };
        let entry = out.entry(rung.clone()).or_default();
        if let Some(rest) = line.strip_prefix("- pass: `") {
            if let Some((name, _)) = rest.split_once('`') {
                entry.0.insert(name.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("- `")
            && let Some((name, why)) = rest.split_once('`')
        {
            entry.1.insert(
                name.to_string(),
                why.trim_start_matches(':').trim().to_string(),
            );
        }
    }
    out
}

/// Compare a ladder's report with the committed one: every way it is lower. A rung
/// the new report did not run (no engine) is not compared. Empty when the ladder
/// held or rose.
pub fn compare(committed: &str, now: &str) -> Vec<String> {
    let (was, is) = (read_report(committed), read_report(now));
    let mut out = Vec::new();
    for (name, title) in RUNGS {
        let Some((passed, _)) = was.get(name) else {
            continue;
        };
        let Some((passes, fails)) = is.get(name) else {
            continue;
        };
        if passes.len() < passed.len() {
            out.push(format!(
                "rung {title}: {} pass, the committed ladder has {}",
                passes.len(),
                passed.len()
            ));
        }
        for entry in passed.difference(passes) {
            let why = match fails.get(entry) {
                Some(why) => format!(": {why}"),
                None => " (it is not in the ladder any more)".to_string(),
            };
            out.push(format!(
                "`{entry}` passes rung `{name}` in the committed ladder and does not now{why}"
            ));
        }
    }
    out
}
