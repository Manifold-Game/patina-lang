//! The language reference (`docs/reference/`), the book (`docs/book/`) and the beginners'
//! track (`docs/learn/`), held to the compiler on the toy host.
//!
//! - **Every example compiles.** Each ```` ```patina ```` block on a reference page is a
//!   whole script, built through every stage, the link included, against the toy
//!   host's bundle (`hosts/toy`) as a mod of its own. It must build with no error and
//!   no warning, unless its fence says what it gives (` ```patina fails=P0712 `: the
//!   first error's code; `warns=P0890`: each warning's code, and no error). Blocks that
//!   make one mod together share a `mod=` name; a block's `file=` is its path in the
//!   mod (`scripts/door.pta`); `id=` is its mod id (`game` when not given); `deps=`
//!   names other groups of the page whose `pub` surfaces it is built against.
//! - **The host an example is built on** is the toy unless its fence names
//!   another: `host=net` builds the group on the net host (`hosts/net`), the second
//!   test host, which declares what the toy doesn't (many nodes, a local side,
//!   replication, rollback, records, input) and lacks what the toy has (`print`,
//!   `random`, a ledger). A group's dependencies are built on its host.
//! - **What else a mod holds:** a ```` ```ron ```` block with `mod=` and
//!   `file=data/<folder>/<name>.ron` is one of the group's data files, read as the
//!   records of the kind whose folder it is in. A fence's `assets=` lists the asset
//!   keys the mod's catalogue holds, each `kind:key` (`sound:game:boom`), and
//!   `strangers=` those only a mod it doesn't depend on declares, each
//!   `kind:key@mod`.
//! - **A dependency another toolchain built** is a ```` ```patina-interface ```` block:
//!   the interface text that mod ships, its header line first
//!   (`docs/reference/interfaces.md`). Its `mod=` names the group a `deps=` names, and
//!   its `id=` the mod. A dependent is built against the text as a host reads it, so
//!   the block itself builds nothing.
//! - **What a host's project file says of the mod**, which the toy's `patina.toml` has
//!   no key for, a `patina` fence says itself: `missing=` names dependencies that ship
//!   no interface at all, `optional=` the dependencies marked optional, and
//!   `contract=yes` makes the mod a contract mod.
//! - **A save after another**: `after=<group>` builds that earlier group first and
//!   then this one in the same session, as an editor saves one script over another,
//!   so the reload check compares the two (P0970 to P0974). `released=<group>` builds
//!   this one against the shape ledger a publish of that group records, as the next
//!   release of the mod: its saved parts take their next versions, and an
//!   `upgrade(old)` reads what that release saved.
//! - **Every core error code is in the catalogue.** The codes the core's sources
//!   raise and the codes `docs/reference/errors/` explains are the same set, and the
//!   catalogue's index (`docs/reference/errors/README.md`) is generated from both:
//!   `PATINA_REGEN_REFERENCE=1` writes it, and without it the test fails when it is
//!   stale.
//! - **Every entry shows its mistake.** Each code's entry has an example that gives
//!   it (`fails=` or `warns=` that code), on the toy or the net host, or says why
//!   neither can show one, in a paragraph that starts `**No toy example.**`.
//!
//! `PATINA_REFERENCE=<text>` checks only the pages whose path contains `<text>`, and
//! every failure is listed, not the first.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::{Build, Db};
use patina_net::NetHost;
use patina_sema::Assets;
use patina_sema::interface::Interface;
use patina_syntax::LineIndex;
use patina_toy::ToyHost;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reference() -> PathBuf {
    root().join("docs/reference")
}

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

/// One mod an example builds: its scripts and what it must give.
#[derive(Default)]
struct Example {
    name: String,
    line: usize,
    id: String,
    files: Vec<(String, String)>,
    fails: Option<String>,
    warns: BTreeSet<String>,
    deps: Vec<String>,
    /// A ```` ```patina-interface ```` group's text: a dependency another
    /// toolchain built, which builds nothing itself.
    interface: Option<String>,
    /// Dependencies that ship no interface (`missing=`).
    missing: Vec<String>,
    /// Dependencies marked optional (`optional=`).
    optional: BTreeSet<String>,
    /// Whether the mod is a contract mod (`contract=yes`).
    contract: bool,
    /// The group this one is saved after, in the same session (`after=`).
    after: Option<String>,
    /// The group whose release this one is built against (`released=`).
    released: Option<String>,
    /// The host it is built on (`host=`): the toy's id unless the fence names one.
    host: String,
    /// Its data files, each by its path under `data/` (```` ```ron file=data/… ````).
    data: Vec<(String, String)>,
    /// The asset keys its catalogue holds (`assets=`), each kind and key.
    assets: Vec<(String, String)>,
    /// Keys only a mod it doesn't depend on declares (`strangers=`): kind, key and
    /// that mod's id.
    strangers: Vec<(String, String, String)>,
}

/// `kind:key` read as its kind and key (the key keeps its own `:`).
fn kind_key(item: &str) -> Option<(String, String)> {
    let (kind, key) = item.split_once(':')?;
    Some((kind.to_string(), key.to_string()))
}

/// The examples of a page, in order of first line: each lone ```` ```patina ````
/// block, each `mod=` group, and each ```` ```patina-interface ```` block.
fn examples(page: &str) -> Result<Vec<Example>, String> {
    let mut groups: Vec<Example> = Vec::new();
    for (n, f) in fences(page).into_iter().enumerate() {
        if f.lang == "patina-interface" {
            let Some(name) = f.attrs.get("mod") else {
                return Err(format!("line {}: an interface needs `mod=`", f.line));
            };
            if groups.iter().any(|g| g.name == *name) {
                return Err(format!("line {}: `{name}` twice", f.line));
            }
            groups.push(Example {
                name: name.clone(),
                line: f.line,
                id: f.attrs.get("id").cloned().unwrap_or_else(|| name.clone()),
                interface: Some(f.text),
                ..Example::default()
            });
            continue;
        }
        if f.lang == "ron" {
            let (Some(group), Some(path)) = (f.attrs.get("mod"), f.attrs.get("file")) else {
                continue;
            };
            let Some(under) = path.strip_prefix("data/") else {
                return Err(format!("line {}: a data file is under `data/`", f.line));
            };
            let Some(g) = groups.iter_mut().find(|g| g.name == *group) else {
                return Err(format!(
                    "line {}: `mod={group}` names no group above it",
                    f.line
                ));
            };
            g.data.push((under.to_string(), f.text));
            continue;
        }
        if f.lang != "patina" {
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
                    host: patina_toy::ID.into(),
                    ..Example::default()
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[at];
        let path = match f.attrs.get("file") {
            Some(p) => p.clone(),
            None => format!("scripts/example{}.pta", g.files.len()),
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
                "deps" => g.deps.extend(list()),
                "missing" => g.missing.extend(list()),
                "optional" => g.optional.extend(list()),
                "contract" if v == "yes" => g.contract = true,
                "after" => g.after = Some(v.clone()),
                "released" => g.released = Some(v.clone()),
                "host" if [patina_toy::ID, patina_net::ID].contains(&v.as_str()) => {
                    g.host = v.clone()
                }
                "assets" | "strangers" => {
                    for item in v.split(',') {
                        let bad = || format!("line {}: `{k}` has `{item}`", f.line);
                        if k == "assets" {
                            g.assets.push(kind_key(item).ok_or_else(bad)?);
                        } else {
                            let (kk, owner) = item.rsplit_once('@').ok_or_else(bad)?;
                            let (kind, key) = kind_key(kk).ok_or_else(bad)?;
                            g.strangers.push((kind, key, owner.to_string()));
                        }
                    }
                }
                _ => return Err(format!("line {}: unknown attribute `{k}`", f.line)),
            }
        }
    }
    Ok(groups)
}

/// The database for `ex`, built against the surfaces of `deps`.
fn db_of(ex: &Example, deps: Vec<Interface>) -> Db {
    let backend: Arc<dyn HostBackend> = match ex.host.as_str() {
        patina_net::ID => NetHost.backend(),
        _ => ToyHost.backend(),
    };
    let mut db = Db::new(backend);
    if !ex.assets.is_empty() || !ex.strangers.is_empty() {
        let mut assets = Assets::default();
        for (kind, key) in &ex.assets {
            assets.add(kind, key.clone());
        }
        for (kind, key, owner) in &ex.strangers {
            assets.add(kind, key.clone());
            assets.set_stranger(kind, key, owner);
        }
        db.set_assets(assets);
    }
    for (path, text) in &ex.data {
        db.set_data(path, text.clone());
    }
    let missing = ex
        .missing
        .iter()
        .map(|id| Interface::missing(id, "it was built by a tool that writes none"));
    db.set_interfaces(deps.into_iter().chain(missing).collect());
    db.set_optional_deps(ex.optional.clone());
    db.set_contract(ex.contract);
    for (path, text) in &ex.files {
        db.set_file(path, text.clone());
    }
    db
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
    if let Some(why) = b.diagnostics.iter().find_map(|d| other_hosts_noun(ex, d)) {
        return Some(why);
    }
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
            if warned != ex.warns {
                return Some(format!(
                    "wants warnings {:?}, gives:\n{}",
                    ex.warns.iter().collect::<Vec<_>>(),
                    said(b)
                ));
            }
            b.linked
                .is_none()
                .then(|| "builds no component".to_string())
        }
    }
}

/// Nouns of Manifold's games that the toy and the net host have no word for: a core
/// message on either names its things in that host's words or the core's neutral ones
/// (`unit`, `entity`, `host`), so one of these in what a diagnostic says is a noun the
/// core wrote in for one host (the independent audit of 2026-12-08, D18). A word the
/// example's own text uses (a struct it calls `Player`) is its writer's, not the
/// core's.
const OTHER_HOSTS_NOUNS: &[&str] = &[
    "player",
    "players",
    "component",
    "components",
    "inspector",
    "inspector's",
    "item id",
    "item ids",
    "brush",
    "gizmo",
    "realm",
    "team",
    "loot",
    "client",
    "server",
    "predicted",
    "comes from data",
];

/// What `d` says in a noun of another host's (see [`OTHER_HOSTS_NOUNS`]), if it does.
fn other_hosts_noun(ex: &Example, d: &patina_sema::Diagnostic) -> Option<String> {
    let own: String = ex
        .files
        .iter()
        .map(|(_, t)| t.to_lowercase())
        .collect::<Vec<_>>()
        .join(
            "
",
        );
    let texts = std::iter::once(d.message.as_str())
        .chain(d.help.as_deref())
        .chain(d.labels.iter().map(|(_, l)| l.as_str()))
        .chain(d.elsewhere.iter().map(|(_, _, l)| l.as_str()))
        .chain(d.fixes.iter().map(|f| f.title.as_str()));
    for text in texts {
        let lower = text.to_lowercase();
        for word in OTHER_HOSTS_NOUNS {
            if has_word(&lower, word) && !has_word(&own, word) {
                return Some(format!(
                    "{} says `{word}`, which the host it is built on has no word for: {text:?}",
                    d.code
                ));
            }
        }
    }
    None
}

/// Whether `text` holds `word` as a word of its own: not inside a longer one.
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !part(before) && !part(after)
    })
}

/// Every page of the reference, by its path under `docs/reference/`, then every page of
/// the book (`docs/book/`) and of the beginners' track (`docs/learn/`), by its path there
/// behind `book/` or `learn/`: their examples are held to the compiler the same way.
fn pages() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (top, prefix) in [
        (reference(), ""),
        (root().join("docs/book"), "book/"),
        (root().join("docs/learn"), "learn/"),
    ] {
        if !top.is_dir() {
            continue;
        }
        let mut stack = vec![top.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).expect("a docs folder").flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "md") {
                    let rel = p
                        .strip_prefix(&top)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((
                        format!("{prefix}{rel}"),
                        std::fs::read_to_string(&p).unwrap(),
                    ));
                }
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
            if let Some(text) = &ex.interface {
                match Interface::read_section(&ex.id, text.as_bytes()) {
                    Ok(read) => {
                        surfaces.insert(ex.name.clone(), read);
                    }
                    Err(why) => failures.push(format!("{rel}:{}: {why}", ex.line)),
                }
                continue;
            }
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
            let earlier = |name: &Option<String>| {
                let name = name.as_ref()?;
                examples
                    .iter()
                    .find(|e| e.name == *name && e.line < ex.line)
            };
            let built = match (earlier(&ex.after), earlier(&ex.released)) {
                (Some(before), _) => {
                    let mut db = db_of(before, deps.clone());
                    db.build(&before.id, &ShapeLedger::default());
                    for (path, text) in &ex.files {
                        db.set_file(path, text.clone());
                    }
                    db.build(&ex.id, &ShapeLedger::default())
                }
                (None, Some(release)) => {
                    let published = db_of(release, deps.clone())
                        .build(&release.id, &ShapeLedger::default())
                        .ledger;
                    db_of(ex, deps.clone()).build(&ex.id, &published)
                }
                (None, None) if ex.after.is_some() || ex.released.is_some() => {
                    failures.push(format!(
                        "{rel}:{}: `after=` or `released=` names no group above it",
                        ex.line
                    ));
                    continue;
                }
                (None, None) => db_of(ex, deps.clone()).build(&ex.id, &ShapeLedger::default()),
            };
            if let Some(why) = judge(ex, &built) {
                failures.push(format!("{rel}:{} ({}): {why}", ex.line, ex.name));
            }
            if !ex.name.starts_with('#') && ex.fails.is_none() {
                surfaces.insert(ex.name.clone(), db_of(ex, deps).interface(&ex.id));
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

/// The core's codes no core source raises: a host's command line reads its project
/// its own way, and says what it couldn't read with the core's code (as
/// `patina-sema/tests/core_codes.rs` lists them).
const FOR_DRIVERS: &[&str] = &["P0100"];

/// Every code the core's sources raise: its severity and the files that raise it
/// (`patina-sema/check.rs`). A code is a `"P0000"` literal outside a file's test
/// module; it is a warning when the diagnostic it starts is made with
/// `Diagnostic::warning`.
fn raised() -> BTreeMap<String, (&'static str, BTreeSet<String>)> {
    let crates = root().join("crates");
    let mut out: BTreeMap<String, (&'static str, BTreeSet<String>)> = BTreeMap::new();
    let mut stack = vec![crates.clone()];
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
            let rel = p.strip_prefix(&crates).unwrap();
            let krate = rel
                .components()
                .next()
                .unwrap()
                .as_os_str()
                .to_string_lossy();
            let place = format!("{krate}/{}", p.file_name().unwrap().to_string_lossy());
            for (at, _) in code.match_indices("\"P0") {
                let lit = &code[at + 1..];
                if lit.len() < 6
                    || !lit[1..5].bytes().all(|b| b.is_ascii_digit())
                    || &lit[5..6] != "\""
                {
                    continue;
                }
                let mut from = at.saturating_sub(300);
                while !code.is_char_boundary(from) {
                    from += 1;
                }
                let before = &code[from..at];
                let statement = &before[before.rfind([';', '{', '}']).map_or(0, |i| i + 1)..];
                let entry = out
                    .entry(lit[..5].to_string())
                    .or_insert(("error", BTreeSet::new()));
                if statement.contains("Diagnostic::warning") {
                    entry.0 = "warning";
                }
                entry.1.insert(place.clone());
            }
        }
    }
    for code in FOR_DRIVERS {
        out.entry(code.to_string())
            .or_insert(("error", BTreeSet::new()))
            .1
            .insert("a host's command".into());
    }
    out
}

/// One entry of the catalogue: its page, its title and its text up to the next
/// entry.
struct Entry {
    page: String,
    title: String,
    text: String,
}

/// The catalogue's entries: each `## P0000: title` heading of a page under
/// `errors/`, by code.
fn explained() -> BTreeMap<String, Entry> {
    let mut out = BTreeMap::new();
    for (rel, text) in pages() {
        if !rel.starts_with("errors/") || rel == "errors/README.md" {
            continue;
        }
        let mut current: Option<String> = None;
        for line in text.lines() {
            if let Some((code, title)) = line.strip_prefix("## ").and_then(|r| r.split_once(": "))
                && code.len() == 5
                && code.starts_with('P')
            {
                let old = out.insert(
                    code.to_string(),
                    Entry {
                        page: rel.clone(),
                        title: title.trim().to_string(),
                        text: String::new(),
                    },
                );
                assert!(old.is_none(), "{code} is explained twice");
                current = Some(code.to_string());
                continue;
            }
            if line.starts_with("## ") || line.starts_with("# ") {
                current = None;
            }
            if let Some(code) = &current {
                let e = out.get_mut(code).unwrap();
                e.text.push_str(line);
                e.text.push('\n');
            }
        }
    }
    out
}

/// The pages of the catalogue, each with the codes it holds and what they cover.
const PAGES: &[(&str, &str, &str)] = &[
    (
        "p01.md",
        "P01xx",
        "Files: a file the build can't read, text that isn't Patina",
    ),
    (
        "p02a.md",
        "P0200–P0219",
        "Names: types, members, cases and functions that don't exist",
    ),
    (
        "p02b.md",
        "P0220–P0299",
        "Names: built-in functions, labels and what crosses between mods",
    ),
    (
        "p03a.md",
        "P0300–P0319",
        "Types: values of the wrong type, assignments and arguments",
    ),
    (
        "p03b.md",
        "P0320–P0399",
        "Types: branches, settings, quantities, text and optionals",
    ),
    (
        "p04a.md",
        "P0400–P0424",
        "Declarations: names, vars, settings and starting values",
    ),
    (
        "p04b.md",
        "P0425–P0449",
        "Declarations: structs, enums and traits",
    ),
    (
        "p04c.md",
        "P0450–P0499",
        "Declarations a host's kinds give meaning to",
    ),
    ("p05.md", "P05xx", "Events and handlers"),
    ("p06.md", "P06xx", "Assets, dependencies and data"),
    (
        "p07a.md",
        "P0700–P0719",
        "Control flow: failure, `match` and patterns",
    ),
    (
        "p07b.md",
        "P0720–P0799",
        "Unique values: looks, handovers, loops and waits",
    ),
    (
        "p08.md",
        "P08xx",
        "The host's prelude, waits and tasks, local code",
    ),
    (
        "p09a.md",
        "P0900–P0949",
        "Values the compiler doesn't build: comparisons, lists, maps, ranges",
    ),
    (
        "p09b.md",
        "P0950–P0999",
        "Upgrades, reloads, saved shapes and the compiler's own limits",
    ),
];

/// The catalogue's index, as generated.
fn index(
    raised: &BTreeMap<String, (&'static str, BTreeSet<String>)>,
    explained: &BTreeMap<String, Entry>,
) -> String {
    let mut out = String::from(
        "# Error codes\n\n\
         <!-- Generated by `crates/patina-toy/tests/reference.rs` from the core's sources and\n\
         the pages beside this one: `PATINA_REGEN_REFERENCE=1 cargo test -p patina-toy --test\n\
         reference` writes it. Edit the pages, not this index. -->\n\n\
         Every diagnostic the compiler gives has a code, `P` and four digits, which stays the\n\
         same across releases so editors, language servers and tests can name it. These are\n\
         the core's codes: the language's own rules, the same on every host. A host's own\n\
         rules have codes of their own, explained in its documentation (Manifold's are in\n\
         [patina-manifold](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/reference/errors/README.md)).\n\n\
         Each code is explained on its page with an example that gives it, and the fix. An\n\
         example is built on the toy host, or on the net host (`hosts/net`), the second\n\
         test host, which declares what the toy doesn't (many nodes, a local side,\n\
         replication, rollback, records, input) and lacks what the toy has. The examples\n\
         are compiled by the reference's test, so each gives the code it is under. A code\n\
         neither host can give (only a host's dialect raises it, or it is the compiler's\n\
         own failure) says why instead, under **No toy example**.\n\n\
         | Page | Codes | What it covers |\n|---|---|---|\n",
    );
    for (page, codes, what) in PAGES {
        out.push_str(&format!("| [{page}]({page}) | {codes} | {what} |\n"));
    }
    out.push_str("\n| Code | Severity | What it says | Raised in |\n|---|---|---|---|\n");
    for (code, (sev, places)) in raised {
        let (page, title) = explained
            .get(code)
            .map(|e| {
                (
                    e.page.trim_start_matches("errors/").to_string(),
                    e.title.clone(),
                )
            })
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
fn every_core_code_is_explained_and_the_index_is_current() {
    let raised = raised();
    let codes: Vec<&str> = raised.keys().map(String::as_str).collect();
    assert_eq!(
        codes,
        patina_sema::dialect::CORE_CODES,
        "the codes the core raises are CORE_CODES"
    );
    let explained = explained();
    let missing: Vec<_> = raised
        .keys()
        .filter(|c| !explained.contains_key(*c))
        .collect();
    let extra: Vec<_> = explained
        .keys()
        .filter(|c| !raised.contains_key(*c))
        .collect();
    let pages: BTreeSet<String> = PAGES
        .iter()
        .map(|(p, _, _)| format!("errors/{p}"))
        .collect();
    let misplaced: Vec<_> = explained
        .iter()
        .filter(|(_, e)| !pages.contains(&e.page))
        .map(|(c, e)| format!("{c} on {}", e.page))
        .collect();
    let index = index(&raised, &explained);
    let path = reference().join("errors/README.md");
    if std::env::var_os("PATINA_REGEN_REFERENCE").is_some() {
        std::fs::write(&path, &index).unwrap();
    }
    assert!(
        missing.is_empty() && extra.is_empty() && misplaced.is_empty(),
        "codes the core raises with no entry: {missing:?}\nentries for no code: {extra:?}\n\
         entries on no page of the index: {misplaced:?}"
    );
    let now = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        now.replace("\r\n", "\n") == index,
        "docs/reference/errors/README.md is stale: run with PATINA_REGEN_REFERENCE=1"
    );
}

#[test]
fn every_entry_shows_its_mistake_or_says_why_not() {
    let mut failures = Vec::new();
    for (code, e) in explained() {
        let shows = fences(&e.text).iter().any(|f| {
            f.lang == "patina"
                && ["fails", "warns"].iter().any(|k| {
                    f.attrs
                        .get(*k)
                        .is_some_and(|v| v.split(',').any(|c| c == code))
                })
        });
        let says = e.text.contains("**No toy example.**");
        match (shows, says) {
            (true, false) | (false, true) => {}
            (false, false) => failures.push(format!("{code}: no example gives it")),
            (true, true) => failures.push(format!("{code}: an example, and a reason for none")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_fence_says_what_its_example_is() {
    let ex = examples(
        "```patina\nactor A {}\n```\n\n```patina mod=two file=scripts/b.pta fails=P0301\nx\n```\n\
         ```patina mod=two file=scripts/c.pta\ny\n```\n```text\nnot checked\n```\n",
    )
    .unwrap();
    assert_eq!(ex.len(), 2);
    assert_eq!(ex[0].files[0].0, "scripts/example0.pta");
    assert_eq!(ex[1].files.len(), 2);
    assert_eq!(ex[1].fails.as_deref(), Some("P0301"));
    let ex = examples(
        "```patina-interface mod=belts id=belts
patina-interface 4 producer=x/1 edition=2026 ns=belts
```
         ```patina deps=belts missing=old optional=belts contract=yes
actor A {}
```
",
    )
    .unwrap();
    assert_eq!(ex.len(), 2);
    assert!(
        ex[0]
            .interface
            .as_deref()
            .is_some_and(|t| t.starts_with("patina-interface 4"))
    );
    assert_eq!(
        (ex[1].missing.clone(), ex[1].contract),
        (vec!["old".to_string()], true)
    );
    assert!(ex[1].optional.contains("belts"));
    assert_eq!(slug("A `let` can't be changed"), "a-let-cant-be-changed");
}
