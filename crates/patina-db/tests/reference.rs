//! The language reference (`docs/reference/`), held to the compiler.
//!
//! - **Every example compiles.** Each ```` ```patina ```` block on a reference page is a
//!   whole script, built through every stage against Manifold's real host bundle as a
//!   mod of its own. It must build with no error and no warning, unless its fence says
//!   what it gives (` ```patina fails=P0712 `: the first error's code; `warns=P0460`:
//!   each warning's code, and no error). Blocks that make one mod together share a
//!   `mod=` name; a block's `file=` is its path in the mod (`scripts/door.pta`,
//!   `data/quests/harvest.ron`, `ui/screens/board.ui.ron`, the shape ledger
//!   `.patina/shapes.txt` its build is given); `uses=` lists the mod's
//!   permissions; `id=` is its mod id (`game` when not given); `deps=` names other
//!   groups of the page whose `pub` surfaces it is built against; `without=` names
//!   engine contract flags it is built as if the engine lacked (what an older
//!   engine says).
//!   ```` ```ron ````, ```` ```text ```` and ```` ```toml ```` blocks are checked only as
//!   files of a group (`mod=`); a group's `mod.toml` gives its permissions, which its
//!   calls are held against (P0445), whether it is a contract mod (P0448), and which
//!   of its dependencies are `optional = true` (P0621 to P0623).
//! - **Every error code is in the catalogue.** The codes the compiler's sources raise
//!   and the codes `docs/reference/errors/` explains are the same set, and the
//!   catalogue's index (`docs/reference/errors/README.md`) is generated from both:
//!   `PATINA_REGEN_REFERENCE=1` writes it, and without it the test fails when it is
//!   stale.
//! - **Every code has one owner.** The core's codes are `CORE_CODES`; the Manifold
//!   host's are its dialect's `CODES`, and the core's it raises too its `BORROWED`.
//!
//! `PATINA_REFERENCE=<text>` checks only the pages whose path contains `<text>`, and
//! every failure is listed, not the first. Fails without an engine
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::interface::Interface;
use patina_syntax::LineIndex;
use review_backend_support::{backend, root};

/// A fenced block of a page.
struct Fence {
    /// The line of its opening fence, from 1.
    line: usize,
    lang: String,
    attrs: BTreeMap<String, String>,
    text: String,
}

/// The fenced blocks of `text`, in order.
fn fences(text: &str) -> Vec<Fence> {
    let mut out = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((i, line)) = lines.next() {
        let trimmed = line.trim_start();
        let Some(info) = trimmed.strip_prefix("```") else {
            continue;
        };
        let indent = line.len() - trimmed.len();
        let mut words = info.split_whitespace();
        let lang = words.next().unwrap_or("").to_string();
        let attrs = words
            .filter_map(|w| w.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut body = String::new();
        for (_, l) in lines.by_ref() {
            if l.trim_start().starts_with("```") {
                break;
            }
            body.push_str(l.get(indent..).unwrap_or(l.trim_start()));
            body.push('\n');
        }
        out.push(Fence {
            line: i + 1,
            lang,
            attrs,
            text: body,
        });
    }
    out
}

/// One mod an example builds: its files and what it must give.
#[derive(Default)]
struct Example {
    name: String,
    line: usize,
    id: String,
    files: Vec<(String, String)>,
    fails: Option<String>,
    warns: BTreeSet<String>,
    uses: Vec<String>,
    deps: Vec<String>,
    without: Vec<String>,
}

/// The examples of a page, in order of first line: each lone ```` ```patina ````
/// block, and each `mod=` group.
fn examples(page: &str) -> Result<Vec<Example>, String> {
    let mut groups: Vec<Example> = Vec::new();
    for (n, f) in fences(page).into_iter().enumerate() {
        let in_group = f.attrs.contains_key("mod");
        if f.lang != "patina" && !(matches!(f.lang.as_str(), "ron" | "text" | "toml") && in_group) {
            continue;
        }
        let group = f
            .attrs
            .get("mod")
            .cloned()
            .unwrap_or_else(|| format!("#{n}"));
        let at = match groups.iter().position(|g| g.name == group) {
            Some(at) => at,
            None => {
                groups.push(Example {
                    name: group.clone(),
                    line: f.line,
                    id: "game".into(),
                    ..Example::default()
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[at];
        let path = match f.attrs.get("file") {
            Some(p) => p.clone(),
            None if f.lang == "patina" => format!("scripts/example{}.pta", g.files.len()),
            None => {
                return Err(format!(
                    "line {}: a `{}` block needs `file=`",
                    f.line, f.lang
                ));
            }
        };
        if g.files.iter().any(|(p, _)| *p == path) {
            return Err(format!("line {}: `{path}` twice in `{group}`", f.line));
        }
        g.files.push((path, f.text));
        for (k, v) in &f.attrs {
            let list = || v.split(',').map(str::to_string);
            match k.as_str() {
                "mod" | "file" => {}
                "id" => g.id = v.clone(),
                "fails" => g.fails = Some(v.clone()),
                "warns" => g.warns.extend(list()),
                "uses" => g.uses.extend(list()),
                "deps" => g.deps.extend(list()),
                "without" => g.without.extend(list()),
                _ => return Err(format!("line {}: unknown attribute `{k}`", f.line)),
            }
        }
    }
    Ok(groups)
}

/// `ex` built against the surfaces of `deps`. Its files are read as the driver
/// reads a mod folder's: a script under `scripts/`; a screen (`*.ui.ron`, one scripts
/// open when it is under `ui/screens/`); a block's
/// definition (`*.block.ron`, as `data/declarations/blocks.ron` would list it); an
/// `assets.txt` of keys listed by hand; any other file under `data/`, which declares
/// what it declares (actions, items, a brain's hooks…) and is checked when it is a
/// kind the scripts declare.
fn build(backend: &Arc<Backend>, ex: &Example, deps: Vec<Interface>) -> Db {
    use patina_manifold::{assets as host_assets, block_defs, brain_defs};
    let mut db = Db::new(match ex.without.is_empty() {
        true => backend.clone(),
        false => review_backend_support::without(&ex.without).expect("an engine"),
    });
    let mut known = base_assets().clone();
    db.set_uses(ex.uses.clone());
    db.set_interfaces(deps);
    for (path, text) in &ex.files {
        if path.ends_with(".ui.ron") {
            // A screen under `ui/screens/` is one scripts open, `@<mod>:<stem>`, about
            // what its document says, as the driver reads it [C5; items-screens-1].
            if let Some(stem) = path
                .strip_prefix("assets/")
                .unwrap_or(path)
                .strip_prefix("ui/screens/")
                .and_then(|p| p.strip_suffix(".ui.ron"))
            {
                host_assets::add_screen_file(&mut known, &ex.id, stem, text);
            }
            db.set_screen(path, text.clone());
        } else if path.ends_with(".block.ron") {
            let def = block_defs::read(path, text)
                .unwrap_or_else(|| panic!("`{path}` is not a block's definition"));
            known.add_block(def);
        } else if path == "mod.toml" {
            // The mod's own: its permissions, held against its calls (P0445), and
            // whether it is a contract mod (P0448).
            db.set_uses(patina_manifold::package::uses_of_mod_toml(text));
            db.set_manifest(Some(text.clone()));
            db.set_contract(text.lines().any(|l| {
                l.split('#').next().unwrap_or("").replace(' ', "") == "kind=\"contract\""
            }));
            // Its dependencies marked `optional = true` (P0621 to P0623).
            let mut section = "";
            let mut optional = std::collections::BTreeSet::new();
            for line in text.lines() {
                let l = line.split('#').next().unwrap_or("").trim();
                if l.starts_with('[') {
                    section = l;
                } else if section == "[deps]"
                    && let Some((id, v)) = l.split_once('=')
                    && v.replace(' ', "").contains("optional=true")
                {
                    optional.insert(id.trim().trim_matches('"').to_string());
                }
            }
            db.set_optional_deps(optional);
        } else if path == ".patina/shapes.txt" {
            // Given to the build ([`ledger_of`]).
        } else if path == "assets.txt" {
            host_assets::add_listed(&mut known, text);
        } else if let Some(data) = path.strip_prefix("data/") {
            let mut file = patina_sema::Assets::default();
            host_assets::add_data_file(&mut file, path, text);
            if brain_defs::is_brain_file(path) {
                file.add_brain_data(brain_defs::read(path, text, &backend.slots));
            }
            known.extend(&file);
            db.set_data(data, text.clone());
        } else {
            db.set_file(path, text.clone());
        }
    }
    host_assets::finish(&mut known);
    db.set_assets(known);
    db
}

/// The shape ledger an example's build is given: its `.patina/shapes.txt`, else none.
fn ledger_of(ex: &Example) -> Result<patina_backend::ShapeLedger, String> {
    match ex.files.iter().find(|(p, _)| p == ".patina/shapes.txt") {
        Some((_, text)) => {
            patina_backend::ShapeLedger::parse(text).map_err(|e| format!("its ledger: {e:?}"))
        }
        None => Ok(Default::default()),
    }
}

/// The keys every example may name: the corpus's catalog (`examples/assets.txt`) and
/// the engine's own blocks.
fn base_assets() -> &'static patina_sema::Assets {
    static BASE: std::sync::OnceLock<patina_sema::Assets> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        let mut known =
            patina_sema::Assets::parse(&review_backend_support::read("examples/assets.txt"));
        review_backend_support::add_base_sockets(&mut known);
        let engine = review_backend_support::engine().expect("an engine");
        let content = patina_host::read_engine_content(&engine).expect("the engine's content list");
        patina_manifold::assets::add_engine(&mut known, &content);
        known
    })
}

/// What is wrong with `b` for `ex`, if anything.
fn judge(ex: &Example, b: &Build) -> Option<String> {
    let said = |b: &Build| {
        b.diagnostics
            .iter()
            .map(|d| {
                let text = ex
                    .files
                    .iter()
                    .find(|(p, _)| *p == d.file)
                    .map(|(_, t)| t.as_str())
                    .unwrap_or("");
                let lc = LineIndex::new(text).line_col(d.range.start);
                format!(
                    "    {} {}:{}:{}: {}",
                    d.code,
                    d.file,
                    lc.line,
                    lc.col,
                    d.message.replace('\n', " ")
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let first_error = b.diagnostics.iter().find(|d| d.is_error());
    match (&ex.fails, first_error) {
        (Some(want), Some(d)) if d.code == want => None,
        (Some(want), Some(_)) => Some(format!("wants {want} first, gives:\n{}", said(b))),
        (Some(want), None) => Some(format!("wants {want}, gives no error:\n{}", said(b))),
        (None, Some(_)) => Some(format!("wants no error, gives:\n{}", said(b))),
        (None, None) => {
            let warned: BTreeSet<String> = b
                .diagnostics
                .iter()
                .filter(|d| !d.is_error())
                .map(|d| d.code.to_string())
                .collect();
            (warned != ex.warns).then(|| {
                format!(
                    "wants warnings {:?}, gives:\n{}",
                    ex.warns.iter().collect::<Vec<_>>(),
                    said(b)
                )
            })
        }
    }
}

fn reference() -> PathBuf {
    root().join("docs/reference")
}

/// Every page of the reference, by its path under `docs/reference/`.
fn pages() -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![reference()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).expect("docs/reference").flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "md") {
                let rel = p
                    .strip_prefix(reference())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push((rel, std::fs::read_to_string(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn wanted(rel: &str) -> bool {
    std::env::var("PATINA_REFERENCE").map_or(true, |w| rel.contains(&w))
}

#[test]
fn every_example_in_the_reference_compiles() {
    let backend = backend().expect("an engine");
    let mut failures = Vec::new();
    let mut count = 0;
    for (rel, text) in pages() {
        if !wanted(&rel) {
            continue;
        }
        let examples = match examples(&text) {
            Ok(e) => e,
            Err(e) => {
                failures.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let mut surfaces: BTreeMap<String, Interface> = BTreeMap::new();
        for ex in &examples {
            count += 1;
            let mut deps = Vec::new();
            for d in &ex.deps {
                match surfaces.get(d) {
                    Some(s) => deps.push(s.clone()),
                    None => failures.push(format!(
                        "{rel}:{}: `deps={d}` names no group above it",
                        ex.line
                    )),
                }
            }
            let mut db = build(&backend, ex, deps.clone());
            let ledger = match ledger_of(ex) {
                Ok(l) => l,
                Err(e) => {
                    failures.push(format!("{rel}:{}: {e}", ex.line));
                    continue;
                }
            };
            let built = db.build(&ex.id, &ledger);
            if let Some(why) = judge(ex, &built) {
                failures.push(format!("{rel}:{} ({}): {why}", ex.line, ex.name));
            }
            if !ex.name.starts_with('#') && ex.fails.is_none() {
                let mut db = build(&backend, ex, deps);
                surfaces.insert(ex.name.clone(), db.interface(&ex.id));
            }
        }
    }
    eprintln!("{count} examples checked");
    assert!(
        failures.is_empty(),
        "{} of {count} examples fail:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert!(count > 0 || std::env::var("PATINA_REFERENCE").is_ok());
}

// ---- the error catalogue ----------------------------------------------------------

/// Every code the compiler's sources raise: its severity and the files that raise
/// it (`patina-sema/check.rs`). A code is a `"P0000"` literal outside a file's
/// test module; it is a warning when the diagnostic it starts is made with
/// `Diagnostic::warning`.
fn raised() -> BTreeMap<String, (&'static str, BTreeSet<String>)> {
    let mut out: BTreeMap<String, (&'static str, BTreeSet<String>)> = BTreeMap::new();
    let mut stack = vec![root().join("crates")];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests" && n != "target") {
                    stack.push(p);
                }
                continue;
            }
            if p.extension().is_none_or(|x| x != "rs")
                || !p.components().any(|c| c.as_os_str() == "src")
            {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            let code = match text.find("#[cfg(test)]\nmod tests") {
                Some(at) => &text[..at],
                None => &text[..],
            };
            let rel = p.strip_prefix(root().join("crates")).unwrap();
            let krate = rel
                .components()
                .next()
                .unwrap()
                .as_os_str()
                .to_string_lossy();
            let file = p.file_name().unwrap().to_string_lossy();
            let place = format!("{krate}/{file}");
            for (at, _) in code.match_indices("\"P0") {
                let lit = &code[at + 1..];
                if lit.len() < 6
                    || !lit[1..5].bytes().all(|b| b.is_ascii_digit())
                    || &lit[5..6] != "\""
                {
                    continue;
                }
                let name = lit[..5].to_string();
                let mut from = at.saturating_sub(300);
                while !code.is_char_boundary(from) {
                    from += 1;
                }
                let before = &code[from..at];
                let statement = &before[before.rfind([';', '{', '}']).map_or(0, |i| i + 1)..];
                let warning = statement.contains("Diagnostic::warning");
                let entry = out.entry(name).or_insert(("error", BTreeSet::new()));
                if warning {
                    entry.0 = "warning";
                }
                entry.1.insert(place.clone());
            }
        }
    }
    out
}

/// The catalogue's entries: each `## P0000: title` heading of a page under
/// `errors/`, with its page and title.
fn explained() -> BTreeMap<String, (String, String)> {
    let mut out = BTreeMap::new();
    for (rel, text) in pages() {
        if !rel.starts_with("errors/") || rel == "errors/README.md" {
            continue;
        }
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("## ") else {
                continue;
            };
            let Some((code, title)) = rest.split_once(": ") else {
                continue;
            };
            if code.len() == 5 && code.starts_with('P') {
                let old = out.insert(code.to_string(), (rel.clone(), title.trim().to_string()));
                assert!(old.is_none(), "{code} is explained twice");
            }
        }
    }
    out
}

/// The catalogue's index, as generated.
fn index(
    raised: &BTreeMap<String, (&'static str, BTreeSet<String>)>,
    explained: &BTreeMap<String, (String, String)>,
) -> String {
    let mut out = String::from(
        "# Error codes\n\n\
         <!-- Generated by `crates/patina-db/tests/reference.rs` from the compiler's sources and\n\
         the pages beside this one: `PATINA_REGEN_REFERENCE=1 cargo test -p patina-db --test\n\
         reference` writes it. Edit the pages, not this index. -->\n\n\
         Every diagnostic the compiler gives has a code, `P` and four digits, which stays the\n\
         same across releases so the studio, the language server and tests can name it. Each\n\
         is explained on the page of its hundred, with an example that gives it and the fix.\n\
         The examples are compiled by the reference's test, so each gives the code it is\n\
         under.\n\n\
         | Hundred | What it covers |\n|---|---|\n",
    );
    let hundreds = [
        (
            "p01.md",
            "P01",
            "Files: a syntax error, a file the build can't read",
        ),
        (
            "p02.md",
            "P02",
            "Names: what a name means, and where it may be used",
        ),
        (
            "p03.md",
            "P03",
            "Types: values of the wrong type, optionals, numbers and units",
        ),
        (
            "p04.md",
            "P04",
            "Declarations, handlers, timers, blocks and creatures",
        ),
        (
            "p05.md",
            "P05",
            "Events, handlers, input, timers and requests",
        ),
        ("p06.md", "P06", "Data files and screens"),
        (
            "p07.md",
            "P07",
            "Control flow, `match`, failure, waits and unique values",
        ),
        (
            "p08.md",
            "P08",
            "Tasks, predicted and client code, mods working together",
        ),
        (
            "p09.md",
            "P09",
            "Builds, reloads, saved state, editor code and the compiler's own limits",
        ),
    ];
    for (page, h, what) in hundreds {
        out.push_str(&format!("| [{h}xx]({page}) | {what} |\n"));
    }
    out.push_str("\n| Code | Severity | What it says | Raised in |\n|---|---|---|---|\n");
    for (code, (sev, places)) in raised {
        let (page, title) = explained
            .get(code)
            .map(|(p, t)| (p.trim_start_matches("errors/").to_string(), t.clone()))
            .unwrap_or_default();
        let anchor = format!("{}-{}", code.to_lowercase(), slug(&title));
        let places: Vec<_> = places.iter().map(|p| format!("`{p}`")).collect();
        out.push_str(&format!(
            "| [{code}]({page}#{anchor}) | {sev} | {title} | {} |\n",
            places.join(", ")
        ));
    }
    out
}

/// GitHub's anchor for a heading's text after the code.
fn slug(title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            s.extend(c.to_lowercase());
        } else if c == ' ' {
            s.push('-');
        }
    }
    s
}

#[test]
fn every_error_code_is_explained_and_the_index_is_current() {
    let raised = raised();
    let explained = explained();
    let missing: Vec<_> = raised
        .keys()
        .filter(|c| !explained.contains_key(*c))
        .collect();
    let extra: Vec<_> = explained
        .keys()
        .filter(|c| !raised.contains_key(*c))
        .collect();
    let index = index(&raised, &explained);
    let path = reference().join("errors/README.md");
    if std::env::var_os("PATINA_REGEN_REFERENCE").is_some() {
        std::fs::write(&path, &index).unwrap();
    }
    assert!(
        missing.is_empty() && extra.is_empty(),
        "codes the compiler raises with no entry: {missing:?}\nentries for no code: {extra:?}"
    );
    let now = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        now.replace("\r\n", "\n") == index,
        "docs/reference/errors/README.md is stale: run with PATINA_REGEN_REFERENCE=1"
    );
}

/// Whether a source place (`patina-manifold/predict.rs`) is the Manifold host's.
fn manifolds(place: &str) -> bool {
    place.starts_with("patina-manifold/")
}

/// Each code has one owner: the core's are `CORE_CODES`, Manifold's its dialect's
/// `CODES` (with their error-index titles), and a core code Manifold's source
/// raises too is in its `BORROWED`.
#[test]
fn each_code_has_one_owner() {
    let raised = raised();
    let codes = |keep: &dyn Fn(&BTreeSet<String>) -> bool| -> Vec<&str> {
        raised
            .iter()
            .filter(|(_, (_, places))| keep(places))
            .map(|(code, _)| code.as_str())
            .collect()
    };
    let core = codes(&|p| p.iter().any(|p| !manifolds(p)));
    assert_eq!(
        core,
        patina_sema::dialect::CORE_CODES,
        "CORE_CODES is the codes a core crate's source raises"
    );
    let own = codes(&|p| p.iter().all(|p| manifolds(p)));
    let declared: Vec<&str> = patina_manifold::dialect::codes::CODES
        .iter()
        .map(|c| c.code)
        .collect();
    assert_eq!(
        own, declared,
        "Manifold's CODES is the codes only its source raises"
    );
    let borrowed = codes(&|p| p.iter().any(|p| manifolds(p)) && p.iter().any(|p| !manifolds(p)));
    assert_eq!(
        borrowed,
        patina_manifold::dialect::codes::BORROWED,
        "Manifold's BORROWED is the core's codes its source raises too"
    );
    let explained = explained();
    for c in patina_manifold::dialect::codes::CODES {
        assert_eq!(
            Some(c.summary),
            explained.get(c.code).map(|(_, title)| title.as_str()),
            "{}'s summary is its error-index title",
            c.code
        );
    }
}

#[test]
fn a_fence_says_what_its_example_is() {
    let ex = examples(
        "```patina\ncomponent A {}\n```\n\n```patina mod=two file=scripts/b.pta fails=P0301\nx\n```\n\
         ```ron mod=two file=data/q/a.ron\n()\n```\n```ron\nnot checked\n```\n",
    )
    .unwrap();
    assert_eq!(ex.len(), 2);
    assert_eq!(ex[0].files[0].0, "scripts/example0.pta");
    assert_eq!(ex[1].files.len(), 2);
    assert_eq!(ex[1].fails.as_deref(), Some("P0301"));
    assert_eq!(slug("A `let` can't be changed"), "a-let-cant-be-changed");
}
