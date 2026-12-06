//! Patina 1.0, criterion 2 (reach-1): every member, event and resource of the
//! engine's `host.json` is reached from Patina or written down as not reached, so a
//! new engine call can't go unnoticed.
//!
//! Each name is in exactly one of three places:
//!
//! - **bound**: a prelude item names it (`host fn … = "Kind.member"`, `host let`,
//!   `host set`, `host event`), read as the checker reads the prelude;
//! - **reached by the compiled code**: `docs/host-api.md`, "Reached by the compiled
//!   code", with the construct that reaches it;
//! - **not reached**: `docs/host-api.md`, "Not reached", with its status (`left out`
//!   or `waits`) and why.
//!
//! A prelude target that isn't a `guest:` name must be a `host.json` name of the
//! right sort (a `host event` names an event; the rest name members). A "reached"
//! row must still be true of the backend's source: the function's interface and
//! name, the op's record, the event's or resource's name appear in it.
//!
//! Without an engine it fails (`review_driver_support/engine.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use patina_host::HostDescription;
use patina_sema::prelude::MemberKind;

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::{engine, root};

/// What a `host.json` name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Sort {
    Member,
    Event,
    Resource,
}

impl Sort {
    fn word(self) -> &'static str {
        match self {
            Sort::Member => "member",
            Sort::Event => "event",
            Sort::Resource => "resource",
        }
    }
}

/// Where a name is accounted for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    Bound,
    Reached,
    LeftOut,
    Waits,
}

/// A `host.json` name: `Kind.name`, or a resource's name alone.
type Name = (Sort, String);

/// Every name the description publishes.
fn published(d: &HostDescription) -> BTreeSet<Name> {
    let mut out = BTreeSet::new();
    for (kind, k) in &d.types {
        for m in k.members.keys() {
            out.insert((Sort::Member, format!("{kind}.{m}")));
        }
        for e in k.events.keys() {
            out.insert((Sort::Event, format!("{kind}.{e}")));
        }
    }
    for r in d.resources.keys() {
        out.insert((Sort::Resource, r.clone()));
    }
    out
}

/// The prelude's host targets: (sort, name, the prelude item that names it). A
/// `guest:` target is the backend's own and names nothing in `host.json`.
fn prelude_targets(fail_codes: &[String]) -> Vec<(Sort, String, String)> {
    let text = patina_manifold::bindings::prelude_text(fail_codes);
    let (p, diags) = patina_sema::prelude::read(&text, &patina_manifold::bindings::surface());
    assert!(diags.is_empty(), "the Manifold prelude: {diags:?}");
    let mut out = Vec::new();
    for m in p.all_members() {
        if let Some(t) = &m.target
            && !t.starts_with("guest:")
        {
            let what = match m.kind {
                MemberKind::Fn => "host fn",
                MemberKind::Let => "host let",
                MemberKind::Set => "host set",
            };
            out.push((Sort::Member, t.clone(), format!("{what} {}", m.name)));
        }
    }
    for e in &p.events {
        if let Some(t) = &e.target
            && !t.starts_with("guest:")
        {
            out.push((Sort::Event, t.clone(), format!("host event {}", e.name)));
        }
    }
    out
}

/// One row of a table in `host-api.md`: its names and the rest of its cells.
#[derive(Debug)]
struct Row {
    names: Vec<String>,
    cells: Vec<String>,
    line: usize,
}

/// The rows of each `### Members` / `### Events` / `### Resources` table under the
/// `## <section>` heading of `doc`.
fn table(doc: &str, section: &str) -> BTreeMap<Sort, Vec<Row>> {
    let mut out: BTreeMap<Sort, Vec<Row>> = BTreeMap::new();
    let mut inside = false;
    let mut sort = None;
    for (i, line) in doc.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            inside = h.trim() == section;
            sort = None;
            continue;
        }
        if !inside {
            continue;
        }
        if let Some(h) = line.strip_prefix("### ") {
            sort = match h.trim() {
                "Members" => Some(Sort::Member),
                "Events" => Some(Sort::Event),
                "Resources" => Some(Sort::Resource),
                other => panic!("host-api.md:{}: `### {other}` under `## {section}`", i + 1),
            };
            continue;
        }
        let Some(sort) = sort else { continue };
        let Some(body) = line.trim().strip_prefix('|') else {
            continue;
        };
        let cells: Vec<String> = body
            .trim_end_matches('|')
            .split('|')
            .map(|c| c.trim().to_string())
            .collect();
        // The header and its rule.
        if cells[0].starts_with("---") || !cells[0].starts_with('`') {
            continue;
        }
        // `Kind.a`, `b`, `Other.c`: a bare name takes the kind before it.
        let mut names = Vec::new();
        let mut kind = String::new();
        for span in cells[0].split('`').skip(1).step_by(2) {
            let full = match span.split_once('.') {
                Some((k, _)) => {
                    kind = k.to_string();
                    span.to_string()
                }
                None if sort == Sort::Resource => span.to_string(),
                None => {
                    assert!(
                        !kind.is_empty(),
                        "host-api.md:{}: `{span}` has no kind before it",
                        i + 1
                    );
                    format!("{kind}.{span}")
                }
            };
            names.push(full);
        }
        out.entry(sort).or_default().push(Row {
            names,
            cells: cells[1..].to_vec(),
            line: i + 1,
        });
    }
    out
}

/// The backend's source, comments dropped: where a "reached" row must still be true.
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
                let text = std::fs::read_to_string(&p).unwrap();
                for line in text.lines() {
                    let code = line.split("//").next().unwrap_or_default();
                    out.push_str(code);
                    out.push('\n');
                }
            }
        }
    }
    let mut out = String::new();
    walk(&root().join("crates/patina-manifold/src"), &mut out);
    out
}

/// Whether the backend's source still reaches `name` as a row says.
fn still_reached(d: &HostDescription, src: &str, sort: Sort, name: &str) -> Result<(), String> {
    let quoted = |s: &str| src.contains(&format!("\"{s}\"")) || src.contains(&format!("#{s}\""));
    match sort {
        Sort::Member => {
            let (kind, member) = name.split_once('.').expect("Kind.member");
            let m = d.member(kind, member)?;
            // Found by its host names (`member_fn("Inventory", "of")`), or by its kind
            // and its member's name apart (`host_fn("Screen", member)` of `"open"`).
            if src.contains(&format!("\"{kind}\", \"{member}\""))
                || (src.contains(&format!("host_fn(\"{kind}\"")) && quoted(member))
            {
                return Ok(());
            }
            if !m.record.is_empty() {
                let variant = m.record.rsplit("::").next().unwrap_or(&m.record);
                return if quoted(variant) {
                    Ok(())
                } else {
                    Err(format!("its op `{}` isn't named", m.record))
                };
            }
            let (iface, func) = m
                .function
                .split_once('#')
                .ok_or_else(|| format!("`{}` names no function", m.function))?;
            let iface_name = iface.rsplit('/').next().unwrap_or(iface);
            if quoted(func) && src.contains(iface_name) {
                Ok(())
            } else {
                Err(format!("`{}` isn't imported", m.function))
            }
        }
        Sort::Event => {
            let (kind, event) = name.split_once('.').expect("Kind.event");
            let ev = d.event(kind, event)?;
            let variant = ev.payload.rsplit("::").next().unwrap_or(&ev.payload);
            if quoted(event) || quoted(variant) {
                Ok(())
            } else {
                Err(format!("neither `{event}` nor `{variant}` is named"))
            }
        }
        Sort::Resource => {
            if quoted(name) {
                Ok(())
            } else {
                Err(format!("`{name}` isn't named"))
            }
        }
    }
}

/// Everything wrong with how `doc` accounts for `d`'s names, and the counts.
fn audit(d: &HostDescription, doc: &str, src: &str) -> (Vec<String>, BTreeMap<String, [usize; 4]>) {
    let fail_codes = d
        .brain_hooks
        .as_ref()
        .map(|b| b.fail_codes.clone())
        .unwrap_or_default();
    let all = published(d);
    let mut wrong = Vec::new();
    let mut place: BTreeMap<Name, Vec<(Place, String)>> = BTreeMap::new();
    for (sort, target, item) in prelude_targets(&fail_codes) {
        let name = (sort, target.clone());
        if !all.contains(&name) {
            let other = if sort == Sort::Member {
                Sort::Event
            } else {
                Sort::Member
            };
            if all.contains(&(other, target.clone())) {
                wrong.push(format!(
                    "the prelude's `{item}` names `{target}`, which is an {} of host.json, not a {}",
                    other.word(),
                    sort.word()
                ));
            } else {
                wrong.push(format!(
                    "the prelude's `{item}` names `{target}`, which host.json has no {} of: \
                     give what the backend makes a `guest:` name",
                    sort.word()
                ));
            }
            continue;
        }
        place
            .entry(name)
            .or_default()
            .push((Place::Bound, format!("prelude `{item}`")));
    }
    for (section, reached) in [
        ("Reached by the compiled code", true),
        ("Not reached", false),
    ] {
        let rows = table(doc, section);
        assert!(!rows.is_empty(), "host-api.md has no `## {section}` tables");
        for (sort, rows) in rows {
            for row in rows {
                let p = if reached {
                    Place::Reached
                } else {
                    match row.cells.first().map(String::as_str) {
                        Some("left out") => Place::LeftOut,
                        Some("waits") => Place::Waits,
                        other => {
                            wrong.push(format!(
                                "host-api.md:{}: status {other:?}, not `left out` or `waits`",
                                row.line
                            ));
                            continue;
                        }
                    }
                };
                if row.cells.last().is_none_or(|why| why.is_empty()) {
                    wrong.push(format!("host-api.md:{}: no reason given", row.line));
                }
                for n in &row.names {
                    let name = (sort, n.clone());
                    if !all.contains(&name) {
                        wrong.push(format!(
                            "host-api.md:{}: `{n}` is no {} of host.json",
                            row.line,
                            sort.word()
                        ));
                        continue;
                    }
                    if reached && let Err(why) = still_reached(d, src, sort, n) {
                        wrong.push(format!(
                            "host-api.md:{}: `{n}` is listed as reached by the compiled code, \
                             but {why} in the backend's source",
                            row.line
                        ));
                    }
                    place
                        .entry(name)
                        .or_default()
                        .push((p.clone(), format!("host-api.md:{}", row.line)));
                }
            }
        }
    }
    let mut counts: BTreeMap<String, [usize; 4]> = BTreeMap::new();
    for name in &all {
        let (sort, n) = name;
        let kind = match sort {
            Sort::Resource => "resources".to_string(),
            _ => format!(
                "{} {}s",
                n.split_once('.').map(|(k, _)| k).unwrap_or_default(),
                sort.word()
            ),
        };
        match place.get(name).map(Vec::as_slice) {
            None | Some([]) => wrong.push(format!(
                "host.json's {} `{n}` is neither bound in the prelude nor listed in \
                 docs/host-api.md: bind it, or list it as reached by the compiled code, \
                 left out or waiting, with why",
                sort.word()
            )),
            Some([(p, _)]) => {
                let i = match p {
                    Place::Bound => 0,
                    Place::Reached => 1,
                    Place::Waits => 2,
                    Place::LeftOut => 3,
                };
                counts.entry(kind).or_insert([0; 4])[i] += 1;
            }
            Some(many) => {
                // A member bound and also imported by the glue is bound: list it once.
                let wheres: Vec<&str> = many.iter().map(|(_, w)| w.as_str()).collect();
                let bound_twice = many.iter().all(|(p, _)| *p == Place::Bound);
                if bound_twice {
                    counts.entry(kind).or_insert([0; 4])[0] += 1;
                } else {
                    wrong.push(format!(
                        "host.json's {} `{n}` is accounted for more than once: {}",
                        sort.word(),
                        wheres.join(", ")
                    ));
                }
            }
        }
    }
    (wrong, counts)
}

fn description(engine: &Path) -> HostDescription {
    let text = std::fs::read_to_string(engine.join("crates/manifold-wit/wit/host.json"))
        .expect("the engine's host.json");
    HostDescription::parse(&text).expect("host.json")
}

fn doc() -> String {
    std::fs::read_to_string(root().join("docs/host-api.md")).expect("docs/host-api.md")
}

#[test]
fn every_host_name_is_reached_or_listed() {
    let Some(engine) = engine() else { return };
    let d = description(&engine);
    let (wrong, counts) = audit(&d, &doc(), &backend_source());
    // The counts the checklist's table is kept from (`docs/patina-1.0.md`, criterion 2).
    eprintln!("kind: bound, reached by the compiled code, waits, left out");
    let mut total = [0; 4];
    for (kind, c) in &counts {
        eprintln!("{kind}: {} {} {} {}", c[0], c[1], c[2], c[3]);
        for i in 0..4 {
            total[i] += c[i];
        }
    }
    eprintln!("total: {} {} {} {}", total[0], total[1], total[2], total[3]);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_new_engine_member_fails_by_name() {
    let Some(engine) = engine() else { return };
    let mut d = description(&engine);
    let sample = d.types["World"].members["tick"].clone();
    d.types
        .get_mut("World")
        .unwrap()
        .members
        .insert("imagined".into(), sample);
    let mut ev = d.types["World"].events["dawn"].clone();
    ev.bit = 63;
    d.types
        .get_mut("World")
        .unwrap()
        .events
        .insert("imagined_event".into(), ev);
    let (wrong, _) = audit(&d, &doc(), &backend_source());
    for name in ["`World.imagined`", "`World.imagined_event`"] {
        assert!(
            wrong
                .iter()
                .any(|w| w.contains(name) && w.contains("neither bound")),
            "{name}: {wrong:#?}"
        );
    }
    assert_eq!(wrong.len(), 2, "{wrong:#?}");
}

#[test]
fn a_listed_name_the_engine_dropped_fails() {
    let Some(engine) = engine() else { return };
    let mut d = description(&engine);
    d.types.get_mut("World").unwrap().members.remove("seed");
    let (wrong, _) = audit(&d, &doc(), &backend_source());
    assert!(
        wrong
            .iter()
            .any(|w| w.contains("`World.seed` is no member of host.json")),
        "{wrong:#?}"
    );
}
