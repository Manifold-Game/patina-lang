//! Every function of the engine's mod interface is accounted for
//! (`docs/engine-interface.md`).
//!
//! `host_reach.rs` holds Patina to the engine's script list (`host.json`). The list
//! is not the engine: it names 164 of the functions under
//! `crates/manifold-wasm-abi/wit/`, and until 2026-11-24 nothing said what became of
//! the rest. Here each function of each interface is in exactly one place:
//!
//! - **on the script list**: a `host.json` member's `function` names it;
//! - a row of one of the page's four tables: **used by the compiled code**, **not for
//!   a game's script**, **not reached** (with its tier), or **unsorted**.
//!
//! A function the engine adds fails by name until it has a row; a row naming a
//! function the engine no longer has fails; a "used by the compiled code" row must
//! still be true of the backend's source (its interface named in full, and the
//! function's name quoted).
//!
//! Without an engine it fails (`review_driver_support/engine.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::{engine, root};

/// An interface and one of its functions: `manifold:core/tasks`, `take-due`.
type Func = (String, String);

/// The page's tables, in the order it has them.
const SECTIONS: [&str; 4] = [
    "Used by the compiled code",
    "Not for a game's script",
    "Not reached",
    "Unsorted",
];

/// The tiers a "not reached" row may name.
const TIERS: [&str; 4] = ["1", "2", "3", "out"];

fn wit_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            wit_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "wit") {
            out.push(p);
        }
    }
}

/// The functions of the interfaces `text` declares: every `name: func` inside an
/// `interface name { … }`, a resource's methods included. A file's package is its
/// `package` line, less a `%` (`world` is a word of the format) and a version.
fn functions_of(text: &str) -> BTreeSet<Func> {
    let mut out = BTreeSet::new();
    let mut package = String::new();
    let mut interface: Option<String> = None;
    let mut depth = 0usize;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or_default().trim();
        if let Some(rest) = line.strip_prefix("package ") {
            let name = rest.trim_end_matches(';').trim();
            package = name.split('@').next().unwrap_or(name).replace('%', "");
        }
        if depth == 0 {
            if let Some(rest) = line.strip_prefix("interface ") {
                let name = rest.trim_end_matches('{').trim();
                interface = Some(format!("{package}/{}", name.replace('%', "")));
            }
        } else if let Some(iface) = &interface
            && let Some((name, rest)) = line.split_once(':')
        {
            let rest = rest.trim_start();
            let name = name.trim().trim_start_matches('%');
            let is_func = rest.starts_with("func") || rest.starts_with("async func");
            let is_name = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if is_func && is_name {
                out.insert((iface.clone(), name.to_string()));
            }
        }
        depth += line.matches('{').count();
        depth = depth.saturating_sub(line.matches('}').count());
        if depth == 0 {
            interface = None;
        }
    }
    out
}

/// Every function of the engine's mod interface.
fn published(engine: &Path) -> BTreeSet<Func> {
    let mut files = Vec::new();
    wit_files(&engine.join("crates/manifold-wasm-abi/wit"), &mut files);
    let mut out = BTreeSet::new();
    for f in files {
        out.extend(functions_of(&std::fs::read_to_string(&f).unwrap()));
    }
    out
}

/// The functions `host.json`'s members name (`manifold:core/tasks#start`).
fn listed(engine: &Path) -> BTreeSet<Func> {
    let text = std::fs::read_to_string(engine.join("crates/manifold-wasm-abi/wit/host.json"))
        .expect("the engine's host.json");
    let d: serde_json::Value = serde_json::from_str(&text).expect("host.json");
    let mut out = BTreeSet::new();
    for kind in d["kinds"].as_object().expect("kinds").values() {
        for member in kind["members"].as_object().expect("members").values() {
            if let Some((iface, func)) = member["function"].as_str().and_then(|f| f.split_once('#'))
            {
                out.insert((iface.to_string(), func.to_string()));
            }
        }
    }
    out
}

/// A row of one of the page's tables.
struct Row {
    section: &'static str,
    interface: String,
    functions: Vec<String>,
    cells: Vec<String>,
    line: usize,
}

fn rows(doc: &str) -> Vec<Row> {
    let mut out = Vec::new();
    let mut section = None;
    for (i, line) in doc.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            section = SECTIONS.iter().copied().find(|s| *s == h.trim());
            continue;
        }
        let Some(section) = section else { continue };
        let Some(body) = line.trim().strip_prefix('|') else {
            continue;
        };
        let cells: Vec<String> = body
            .trim_end_matches('|')
            .split('|')
            .map(|c| c.trim().to_string())
            .collect();
        // The header and its rule.
        if !cells[0].starts_with('`') {
            continue;
        }
        let ticked = |cell: &str| -> Vec<String> {
            cell.split('`')
                .skip(1)
                .step_by(2)
                .map(str::to_string)
                .collect()
        };
        let names = ticked(&cells[0]);
        assert_eq!(
            names.len(),
            1,
            "engine-interface.md:{}: one interface a row",
            i + 1
        );
        out.push(Row {
            section,
            interface: names[0].clone(),
            functions: ticked(&cells[1]),
            cells: cells[2..].to_vec(),
            line: i + 1,
        });
    }
    out
}

/// The backend's source, comments dropped.
fn backend_source() -> String {
    fn walk(dir: &Path, out: &mut String) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                for line in std::fs::read_to_string(&p).unwrap().lines() {
                    out.push_str(line.split("//").next().unwrap_or_default());
                    out.push('\n');
                }
            }
        }
    }
    let mut out = String::new();
    walk(&root().join("crates/patina-manifold/src"), &mut out);
    out
}

/// Everything wrong with how `doc` accounts for `published`, and how many functions
/// are in each place: on the list, then the page's tables in order, then each tier.
fn audit(
    published: &BTreeSet<Func>,
    listed: &BTreeSet<Func>,
    doc: &str,
    src: &str,
) -> (Vec<String>, BTreeMap<String, usize>) {
    let mut wrong = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut placed: BTreeMap<Func, usize> = BTreeMap::new();
    for f in listed {
        if !published.contains(f) {
            wrong.push(format!(
                "host.json names `{}#{}`, which no interface under wit/ has",
                f.0, f.1
            ));
        }
    }
    *counts.entry("on the script list".into()).or_default() = listed.len();
    for row in rows(doc) {
        let at = format!("engine-interface.md:{}", row.line);
        if row.functions.is_empty() {
            wrong.push(format!("{at}: `{}` names no function", row.interface));
        }
        if row.section == "Not reached" {
            let tier = row.cells.first().map(String::as_str).unwrap_or_default();
            if TIERS.contains(&tier) {
                *counts.entry(format!("tier {tier}")).or_default() += row.functions.len();
            } else {
                wrong.push(format!("{at}: `{tier}` is no tier (1, 2, 3 or out)"));
            }
        }
        if row.cells.last().is_none_or(|c| c.is_empty()) {
            wrong.push(format!("{at}: `{}` has no reason", row.interface));
        }
        *counts.entry(row.section.to_string()).or_default() += row.functions.len();
        for name in &row.functions {
            let f = (row.interface.clone(), name.clone());
            if !published.contains(&f) {
                wrong.push(format!(
                    "{at}: the engine has no `{}#{name}` (dropped, or renamed)",
                    row.interface
                ));
                continue;
            }
            if listed.contains(&f) {
                wrong.push(format!(
                    "{at}: `{}#{name}` is on the script list (host.json): host-api.md accounts for it",
                    row.interface
                ));
            }
            if let Some(first) = placed.insert(f, row.line) {
                wrong.push(format!(
                    "{at}: `{}#{name}` already has a row (line {first})",
                    row.interface
                ));
            }
            if row.section == "Used by the compiled code" {
                let quoted =
                    src.contains(&format!("\"{name}\"")) || src.contains(&format!(".{name}\""));
                if !src.contains(&row.interface) || !quoted {
                    wrong.push(format!(
                        "{at}: the backend no longer imports `{}#{name}`",
                        row.interface
                    ));
                }
            }
        }
    }
    for f in published {
        if !listed.contains(f) && !placed.contains_key(f) {
            wrong.push(format!(
                "`{}#{}` is in the engine's mod interface and has no row in \
                 docs/engine-interface.md: say whether the compiled code uses it, it is not \
                 for a script, or it is not reached (and its tier)",
                f.0, f.1
            ));
        }
    }
    (wrong, counts)
}

/// The client views the engine registers (`PLATFORM_CLIENT_SPEC_IDS`): the ids
/// between that constant's name and its closing bracket.
fn client_views(engine: &Path) -> BTreeSet<String> {
    let path = engine.join("crates/manifold-client-state/src/bridged_specs.rs");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let from = text.find("PLATFORM_CLIENT_SPEC_IDS:").unwrap_or_else(|| {
        panic!(
            "{}: no `PLATFORM_CLIENT_SPEC_IDS`: the engine's list of client views moved",
            path.display()
        )
    });
    let list = &text[from..];
    let list = &list[..list.find("];").expect("the list's end")];
    list.lines()
        .map(|l| l.split("//").next().unwrap_or_default().trim())
        .filter_map(|l| l.strip_prefix('"')?.split('"').next())
        .map(str::to_string)
        .collect()
}

/// The views the mod contract publishes: the keys of `[resources]` in `PAYLOADS.toml`.
fn published_views(engine: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(engine.join("crates/manifold-wasm-abi/wit/PAYLOADS.toml"))
        .expect("the engine's PAYLOADS.toml");
    let mut inside = false;
    let mut out = BTreeSet::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[resources]";
        } else if inside && let Some(key) = line.strip_prefix('"') {
            out.extend(key.split('"').next().map(str::to_string));
        }
    }
    out
}

/// The views of the page's "Client views" table, each with its row's line.
fn view_rows(doc: &str) -> Vec<(String, String, usize)> {
    let mut out = Vec::new();
    let mut inside = false;
    for (i, line) in doc.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            inside = h.trim() == "Client views";
            continue;
        }
        let Some(body) = line.trim().strip_prefix('|').filter(|_| inside) else {
            continue;
        };
        let cells: Vec<&str> = body
            .trim_end_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if let Some(view) = cells[0].strip_prefix('`') {
            out.push((
                view.trim_end_matches('`').to_string(),
                cells.get(1).copied().unwrap_or_default().to_string(),
                i + 1,
            ));
        }
    }
    out
}

#[test]
fn every_client_view_is_published_or_has_a_row() {
    let Some(engine) = engine() else { return };
    let served = client_views(&engine);
    let published = published_views(&engine);
    let rows = view_rows(&doc());
    let mut wrong = Vec::new();
    for (view, tier, line) in &rows {
        let at = format!("engine-interface.md:{line}");
        if !served.contains(view) {
            wrong.push(format!("{at}: the engine serves no `{view}`"));
        }
        if published.contains(view) {
            wrong.push(format!(
                "{at}: the contract publishes `{view}`: host-api.md accounts for it"
            ));
        }
        if !TIERS.contains(&tier.as_str()) {
            wrong.push(format!("{at}: `{tier}` is no tier (1, 2, 3 or out)"));
        }
    }
    for view in &served {
        if !published.contains(view) && !rows.iter().any(|(v, ..)| v == view) {
            wrong.push(format!(
                "the engine serves `{view}` to client code and docs/engine-interface.md has no row for it"
            ));
        }
    }
    eprintln!(
        "client views served: {}; published by the contract: {}; with a row: {}",
        served.len(),
        published.len(),
        rows.len()
    );
    assert!(
        wrong.is_empty(),
        "{}",
        wrong.join(
            "
"
        )
    );
}

fn doc() -> String {
    std::fs::read_to_string(root().join("docs/engine-interface.md"))
        .expect("docs/engine-interface.md")
}

#[test]
fn every_function_of_the_mod_interface_is_accounted_for() {
    let Some(engine) = engine() else { return };
    let published = published(&engine);
    let (wrong, counts) = audit(&published, &listed(&engine), &doc(), &backend_source());
    // The counts `docs/patina-1.0.md`'s criterion 2 is kept from.
    eprintln!(
        "functions in the engine's mod interface: {}",
        published.len()
    );
    for (place, n) in &counts {
        eprintln!("{place}: {n}");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_new_engine_function_fails_by_name() {
    let Some(engine) = engine() else { return };
    let mut published = published(&engine);
    published.insert(("manifold:render/camera".into(), "zoom-to".into()));
    let (wrong, _) = audit(&published, &listed(&engine), &doc(), &backend_source());
    assert_eq!(wrong.len(), 1, "{wrong:#?}");
    assert!(
        wrong[0].starts_with("`manifold:render/camera#zoom-to` is in the engine's mod interface"),
        "{}",
        wrong[0]
    );
}

#[test]
fn a_row_for_a_function_the_engine_dropped_fails() {
    let Some(engine) = engine() else { return };
    let mut published = published(&engine);
    let gone = ("manifold:core/timers".to_string(), "ran".to_string());
    assert!(published.remove(&gone), "the engine has core/timers#ran");
    let (wrong, _) = audit(&published, &listed(&engine), &doc(), &backend_source());
    assert_eq!(wrong.len(), 1, "{wrong:#?}");
    assert!(
        wrong[0].contains("the engine has no `manifold:core/timers#ran`"),
        "{}",
        wrong[0]
    );
}

#[test]
fn the_reader_finds_a_resources_methods_and_a_worlds_package() {
    let found = functions_of(
        "package manifold:%world@0.2.0;\n\
         /// A doc line: func\n\
         interface block-ticks {\n    \
             use types.{x};\n    \
             resource handle {\n        read-resource: func(k: string) -> list<u8>;\n    }\n    \
             pause: func();\n    \
             record r { a: u32 }\n\
         }\n\
         world w { import block-ticks; }\n",
    );
    let names: Vec<_> = found.iter().map(|(i, f)| format!("{i}#{f}")).collect();
    assert_eq!(
        names,
        [
            "manifold:world/block-ticks#pause",
            "manifold:world/block-ticks#read-resource"
        ]
    );
}
