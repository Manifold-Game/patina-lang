//! The conformance ladder (docs/compiler-architecture.md, "Test strategy"): how far
//! the compiler gets through the example corpus, rung by rung. The pass counts are
//! the compiler's progress bar; a rung's count only goes up, and
//! [`compare`] (`--ladder --check`, and the crate's test) is what holds it to that.
//!
//! Each example folder is one mod: its scripts are compiled together, against the
//! host prelude and the assets the corpus assumes (what the base library's packs
//! declare, `examples/assets.txt` for what they don't yet, and the engine's own blocks
//! from its content list), through the same database a build uses. The base library is
//! a manifold-base checkout ([`base_checkout`]): its packs' data is read as a build
//! reads a dependency's [K10a]. A folder whose `mod.toml` names more than one mod
//! (the sketchbook writes them one after another, each a `[mod]` with its `id` and
//! its `[dependencies]`) is that many mods: a script named `<mod>__<name>.pta`
//! belongs to `<mod>`, the others to the first, and each mod is built on its own,
//! against the `pub` surface of the mods it lists and nothing else of them.
//!
//! 1. **parses**: a script has no syntax errors in the tree parser;
//! 2. **checks**: it has no errors in resolution and checking, in its folder's mod;
//! 3. **mistakes**: a deliberate mistake, put in its folder's mod in place of the
//!    script declaring the same components, gives its first error exactly as its
//!    `.expect.json` says: the line, the token and the message. A help or a fix that
//!    differs is noted beside the pass, not counted;
//! 4. **compiles**: a script whose mod checks also links into a component. Every
//!    script of its mod must parse: in a folder of several mods, one mod's script
//!    that does not parse yet does not hold back another mod's.
//!
//! Rungs 2 to 4 need the host bundle: an engine checkout. Without one the ladder
//! does not run, unless it is asked for rung 1 alone ([`run`] with no engine).
//!
//! A folder whose scripts use the base library's Scoreboard or Sides is compiled
//! with the stand-ins the test mods carry (`tests/mods/patina-koth/scripts/
//! scoreboard.pta`), and one that uses its Cooldown or Effects with those of
//! `tests/mods/patina-frost/scripts/`, and one that pulls with `motion.pull` with
//! `tests/mods/patina-grapple/scripts/pull.pta`, as the assets come from `examples/assets.txt`:
//! the base library is written in Patina and isn't written yet. One that sends by
//! `world.Mail`, or takes coins with `CoinPurse.withdraw`, is compiled with the
//! auction house's mail and rung 3's coin purse (`tests/mods/patina-auction/
//! scripts/mail.pta`, `tests/mods/patina-coin/scripts/coin_purse.pta`). The report names the
//! stand-ins each folder was built with. A script that declares a component
//! another script of its folder declares too is an alternative (12's `match.pta`
//! beside `frost_staff.pta`): it is built in a mod of its own, as a mistake is.
//!
//! A folder named in [`ON_BASE`] is built on the base library's code instead: it is
//! given no stand-in, and each of its mods sees the `pub` surface of every base code
//! pack (a `base-*` pack with scripts), each pack checked as a mod of its own after
//! the packs it depends on, as a build sees a dependency's [X1, X6]. A folder's
//! dependency on `base` (09's sketch) is the base library: the folder's own `base__`
//! scripts (09's `base__freezable.pta`, base-logic's trait as the example shows it)
//! are still checked and compiled as a mod of their own, but its other mods build
//! against the packs. The report lists the folders on base.
//!
//! A script in a folder's `compare/` is a comparison: an option a decision rejected,
//! written out to compare with what the language does (03's `compare/nowait.pta`,
//! the countdown M2 turned down for `wait`). It counts on rung 1 alone: it parses,
//! and is neither checked nor compiled, so it is on no other rung. The report lists
//! the comparisons.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic, Interface};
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
    /// The folders read as several mods: each mod's id and what it depends on.
    pub mods: BTreeMap<String, Vec<(String, Vec<String>)>>,
    pub compiles: Rung,
    /// Rungs 2 to 4 ran: there was an engine.
    pub engine: bool,
    /// The stand-ins each example folder was built with, by folder.
    pub standins: BTreeMap<String, BTreeSet<String>>,
    /// The example folders built on the base library's code packs ([`ON_BASE`]).
    pub on_base: Vec<String>,
    /// The comparisons: scripts in a folder's `compare/`, on rung 1 alone.
    pub comparisons: Vec<String>,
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

/// The component names a script declares: its components and blocks, and its brushes
/// and gizmos (`gizmo for Hinge`) [rung 16].
fn components_of(src: &str) -> Vec<String> {
    let parse = parse_file(src);
    ast::SourceFile::cast(&parse.tree)
        .map(|sf| {
            sf.components()
                .filter_map(|c| c.name().map(|n| n.text.clone()))
                .chain(sf.blocks().filter_map(|b| b.name().map(|n| n.text.clone())))
                .chain(
                    sf.brushes()
                        .filter_map(|b| b.name().map(|n| n.text.clone())),
                )
                .chain(sf.gizmos().filter_map(|g| {
                    g.target()
                        .and_then(|t| t.name())
                        .map(|n| format!("gizmo for {}", n.text))
                }))
                .collect()
        })
        .unwrap_or_default()
}

/// The block definitions of a folder (`*.block.ron`) that belong to mod `id`: a
/// file named `<mod>__<name>.block.ron` is `<mod>`'s, the others the first mod's,
/// as for scripts. Each is read as the mod's own [B2].
fn block_defs(folder: &Path, id: &str, first: &str) -> Vec<patina_sema::blocks::BlockDef> {
    let Ok(dir) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(".block.ron"))
        .collect();
    files.sort();
    files
        .iter()
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.split_once("__").map_or(first, |(owner, _)| owner) == id
        })
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            let text = std::fs::read_to_string(p).ok()?;
            patina_manifold::block_defs::read(&name, &text)
        })
        .collect()
}

/// Whether `name` is one of a folder's brain files: the corpus writes a brain and
/// its state trees in `*.brain.ron`, and memory kinds in `*.memories.ron` [H2].
fn is_brain_file(name: &str) -> bool {
    name.ends_with(".brain.ron") || name.ends_with(".memories.ron")
}

/// The brain files of a folder that belong to mod `id`, as `(name, text)`: a file
/// named `<mod>__<name>.brain.ron` is `<mod>`'s, the others the first mod's, as for
/// scripts.
fn brain_files(folder: &Path, id: &str, first: &str) -> Vec<(String, String)> {
    let Ok(dir) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| is_brain_file(&p.file_name().unwrap_or_default().to_string_lossy()))
        .collect();
    files.sort();
    files
        .iter()
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.split_once("__").map_or(first, |(owner, _)| owner) == id
        })
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            Some((name, std::fs::read_to_string(p).ok()?))
        })
        .collect()
}

/// A folder's files of the kinds of data its scripts declare: `harvest.quest.ron` is
/// `data/quests/harvest.ron` in the mod (the corpus names a file by its kind, whose
/// folder is the kind's plural) [Q2]. As `(name, path under data/, text)`.
fn data_kind_files(folder: &Path) -> Vec<(String, String, String)> {
    let Ok(dir) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out: Vec<(String, String, String)> = dir
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter_map(|p| {
            let name = p.file_name()?.to_string_lossy().to_string();
            let path = data_kind_name(&name).map(|(stem, kind)| format!("{kind}s/{stem}.ron"))?;
            let text = std::fs::read_to_string(&p).ok()?;
            Some((name, path, text))
        })
        .collect();
    out.sort();
    out
}

/// `harvest.quest.ron` as (`harvest`, `quest`); none for a block's or a brain's.
fn data_kind_name(name: &str) -> Option<(&str, &str)> {
    let base = name.strip_suffix(".ron")?;
    let (stem, kind) = base.rsplit_once('.')?;
    (!["block", "brain", "memories"].contains(&kind) && !stem.is_empty()).then_some((stem, kind))
}

/// The id a data file's root record has: what a `.ron` mistake of a kind of data is
/// matched to the file it stands in for by.
fn root_id(text: &str) -> Option<String> {
    use patina_sema::data::Value;
    let Value::Record { fields, .. } = patina_sema::data::read(text).ok()?.value else {
        return None;
    };
    fields.into_iter().find_map(|(f, _, v)| match v.value {
        Value::Str(s) if f == "id" => Some(s),
        _ => None,
    })
}

/// The first key a data file declares (a brain's, a state tree's or a memory
/// kind's): what a `.ron` mistake is matched to the file it stands in for by.
fn first_key(name: &str, text: &str) -> Option<String> {
    // Keys alone: no place is read.
    let d = patina_manifold::brain_defs::read(name, text, &Default::default());
    d.brains
        .first()
        .map(|b| (b.key.clone(), b.key_range.start))
        .into_iter()
        .chain(d.trees.first().map(|t| (t.key.clone(), t.key_range.start)))
        .chain(
            d.memory_kinds
                .first()
                .map(|k| (k.key.clone(), k.key_range.start)),
        )
        .min_by_key(|(_, at)| *at)
        .map(|(k, _)| k)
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
    /// Health, Button and a CoinPurse that can be added to: each by the name of
    /// its component, its file and its text.
    towers: Vec<(&'static str, String, String)>,
    /// The auction house's mail, and the coin purse it pays into.
    mail: Option<String>,
    purse: Option<String>,
    /// The questbook's stream of what happened to players [rung 13].
    happenings: Option<String>,
    /// The party team's component, whose key names its kind [rung 13].
    party: Option<String>,
    /// The experience's currency and the purse it goes into, which a quest's
    /// `Coins` reward mints into [rung 13].
    gold: Option<String>,
    /// The base library's Hinge, whose handles a gizmo draws [E5; rung 16]: script
    /// 1's, which says it is `base:hinge`.
    hinge: Option<String>,
}

const MAIL: &str = "tests/mods/patina-auction/scripts/mail.pta";
const HAPPENINGS: &str = "tests/mods/patina-quests/scripts/happenings.pta";
const PARTY: &str = "tests/mods/patina-quests/scripts/party.pta";
const PURSE: &str = "tests/mods/patina-coin/scripts/coin_purse.pta";
const GOLD: &str = "tests/mods/patina-quests-gold/scripts/gold.pta";
const HINGE: &str = "examples/scripts/01-door/hinge.pta";

const SCOREBOARD: &str = "tests/mods/patina-koth/scripts/scoreboard.pta";
const PULL: &str = "tests/mods/patina-grapple/scripts/pull.pta";

fn frost_standin(name: &str) -> String {
    format!("tests/mods/patina-frost/scripts/{name}.pta")
}

/// The tower defense's stand-ins: a component's name, and its file's.
const TOWERS: &[(&str, &str)] = &[
    ("Health", "health"),
    ("Button", "button"),
    ("CoinPurse", "coin_purse"),
];

fn towers_standin(name: &str) -> String {
    format!("tests/mods/patina-towers/scripts/{name}.pta")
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
            mail: read(MAIL),
            purse: read(PURSE),
            happenings: read(HAPPENINGS),
            party: read(PARTY),
            gold: read(GOLD),
            hinge: read(HINGE),
            towers: TOWERS
                .iter()
                .filter_map(|(component, file)| {
                    read(&towers_standin(file)).map(|t| (*component, file.to_string(), t))
                })
                .collect(),
        }
    }
}

/// The example folders built on the base library's code, not on stand-ins
/// [ladder-on-base]: each of their mods sees every base code pack's `pub` surface
/// and is given no stand-in. A folder joins once it builds on base as it did on its
/// stand-ins, its e2e test mod too.
pub const ON_BASE: &[&str] = &["08-grapple", "09-freeze-spell", "12-frost-staff"];

/// A base pack's `mod.toml`: its id and namespace (`[package]`), and the ids of the
/// mods it depends on (`[deps]`).
fn pack_of_toml(toml: &str) -> (Option<String>, Option<String>, Vec<String>) {
    let (mut id, mut namespace, mut deps) = (None, None, Vec::new());
    let mut section = String::new();
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).trim().to_string();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim().trim_matches('"').to_string());
        match (section.as_str(), key) {
            ("package", "id") => id = Some(value),
            ("package", "namespace") => namespace = Some(value),
            ("deps", d) => deps.push(d.trim_matches('"').to_string()),
            _ => {}
        }
    }
    (id, namespace, deps)
}

/// Every base code pack's `pub` surface, as a mod that depends on it sees it: each
/// pack (a `base-*` folder of `base` with scripts) checked as a mod of its own,
/// after the code packs it depends on, which it sees [X1, X6]. The packs' data is
/// already in `assets` ([`add_base`]).
pub fn base_surfaces(backend: &Arc<Backend>, assets: &Assets, base: &Path) -> Vec<Interface> {
    let Ok(read) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("base-"))
                && p.join("mod.toml").is_file()
        })
        .collect();
    dirs.sort();
    // Each code pack: its id, namespace, dependencies and scripts.
    type Pack = (String, Option<String>, Vec<String>, Vec<(String, String)>);
    let mut packs: Vec<Pack> = Vec::new();
    for dir in dirs {
        let mut files = Vec::new();
        files_ending(&dir.join("scripts"), ".pta", &mut files);
        if files.is_empty() {
            continue;
        }
        let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap_or_default();
        let (Some(id), namespace, deps) = pack_of_toml(&toml) else {
            continue;
        };
        let scripts = files
            .iter()
            .map(|p| {
                let rel = p
                    .strip_prefix(&dir)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/");
                (rel, std::fs::read_to_string(p).unwrap_or_default())
            })
            .collect();
        packs.push((id, namespace, deps, scripts));
    }
    let mut surfaces: BTreeMap<String, Interface> = BTreeMap::new();
    while !packs.is_empty() {
        // A pack after the code packs it depends on.
        let ready = packs
            .iter()
            .position(|(_, _, deps, _)| !deps.iter().any(|d| packs.iter().any(|(id, ..)| id == d)))
            .unwrap_or(0);
        let (id, namespace, deps, scripts) = packs.remove(ready);
        let seen: Vec<Interface> = deps
            .iter()
            .map(|d| {
                surfaces
                    .get(d)
                    .cloned()
                    .unwrap_or_else(|| Interface::empty(d))
            })
            .collect();
        let (_, _, surface) = build_mod(
            backend,
            assets,
            None,
            &scripts,
            &[],
            namespace.as_deref(),
            &id,
            &seen,
        );
        surfaces.insert(id, surface);
    }
    surfaces.into_values().collect()
}

/// Build the mod `id` of `scripts` (path in the mod, text) against the surfaces
/// of the mods it depends on, with the base library's stand-ins when the scripts
/// name what the stand-ins give. Also the stand-ins used, and the mod's own
/// surface, for the mods that depend on it.
#[allow(clippy::too_many_arguments)] // reason: one mod of a folder, whole
fn build_mod(
    backend: &Arc<Backend>,
    assets: &Assets,
    standins: Option<&Standins>,
    scripts: &[(String, String)],
    data: &[(String, String)],
    namespace: Option<&str>,
    id: &str,
    deps: &[Interface],
) -> (Build, BTreeSet<String>, Interface) {
    let mut db = Db::new(Arc::clone(backend));
    let mut used = BTreeSet::new();
    // A folder on base takes none.
    let none = Standins::default();
    let standins = standins.unwrap_or(&none);
    db.set_assets(assets.clone());
    db.set_interfaces(deps.to_vec());
    db.set_namespace(namespace.map(str::to_string));
    for (path, text) in scripts {
        db.set_file(path, text.clone());
    }
    for (path, text) in data {
        db.set_data(path, text.clone());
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
    // The tower defense's: each when the scripts name its component and none of
    // them declares it. The purse is the one that can be added to, so it stands in
    // only where a script adds to one.
    for (component, file, text) in &standins.towers {
        let declares = scripts
            .iter()
            .any(|(_, t)| t.contains(&format!("component {component}")));
        let wants = scripts.iter().any(|(_, t)| {
            if *component == "CoinPurse" {
                t.contains("CoinPurse?.add(") || t.contains("CoinPurse.add(")
            } else {
                t.contains(component)
            }
        });
        if !declares && wants {
            db.set_file(&format!("scripts/base__{file}.pta"), text.clone());
            used.insert(towers_standin(file));
        }
    }
    // The auction house's: the mail when a script sends by it, and the purse
    // that can be taken from when a script takes from one (or the mail pays
    // into one), each when no script declares it.
    let declares = |c: &str| {
        scripts
            .iter()
            .any(|(_, t)| t.contains(&format!("component {c}")))
    };
    let wants_mail = scripts.iter().any(|(_, t)| t.contains("world.Mail"));
    if wants_mail
        && !declares("Mail")
        && let Some(text) = &standins.mail
    {
        db.set_file("scripts/base__mail.pta", text.clone());
        used.insert(MAIL.to_string());
    }
    let wants_purse = wants_mail
        || scripts
            .iter()
            .any(|(_, t)| t.contains("CoinPurse.withdraw(") || t.contains("CoinPurse.earn("));
    if wants_purse
        && !declares("CoinPurse")
        && !used.contains(&towers_standin("coin_purse"))
        && let Some(text) = &standins.purse
    {
        db.set_file("scripts/base__purse.pta", text.clone());
        used.insert(PURSE.to_string());
    }
    // The currency a quest's reward mints into its purse: when a script mints
    // it, and none declares it [rung 13].
    let wants_gold = scripts.iter().any(|(_, t)| t.contains("Gold.mint("));
    if wants_gold
        && !scripts.iter().any(|(_, t)| t.contains("amount Gold"))
        && !declares("CoinPurse")
        && let Some(text) = &standins.gold
    {
        db.set_file("scripts/base__gold.pta", text.clone());
        used.insert(GOLD.to_string());
    }
    // The base library's Hinge: when a script draws handles for it, and none
    // declares it [E5; rung 16].
    let wants_hinge = scripts.iter().any(|(_, t)| t.contains("gizmo for Hinge"));
    if wants_hinge
        && !declares("Hinge")
        && let Some(text) = &standins.hinge
    {
        db.set_file("scripts/base__hinge.pta", text.clone());
        used.insert(HINGE.to_string());
    }
    // The questbook's stream: when a script hears it, and none declares it.
    let wants_happenings = scripts
        .iter()
        .any(|(_, t)| t.contains("realm.happened") || t.contains("Happenings"));
    if wants_happenings
        && !declares("Happenings")
        && let Some(text) = &standins.happenings
    {
        db.set_file("scripts/base__happenings.pta", text.clone());
        used.insert(HAPPENINGS.to_string());
    }
    // The party: when a script names it, and none declares it.
    let wants_party = scripts.iter().any(|(_, t)| t.contains("Party"));
    if wants_party
        && !declares("Party")
        && let Some(text) = &standins.party
    {
        db.set_file("scripts/base__party.pta", text.clone());
        used.insert(PARTY.to_string());
    }
    let wants_pull = scripts
        .iter()
        .any(|(_, t)| t.contains("motion.pull") && !t.contains("struct Pull"));
    if wants_pull && let Some(text) = &standins.pull {
        db.set_file("scripts/base__pull.pta", text.clone());
        used.insert(PULL.to_string());
    }
    let built = db.build(id, &Default::default());
    (built, used, db.interface(id))
}

/// The mods a folder's `mod.toml` names, as the sketchbook writes them: each
/// `[mod]` with its `id`, and the keys of the `[dependencies]` after it.
fn sketched_mods(toml: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut section = String::new();
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).trim().to_string();
            if section == "mod" {
                out.push((String::new(), Vec::new()));
            }
            continue;
        }
        let (Some((key, value)), Some(last)) = (line.split_once('='), out.last_mut()) else {
            continue;
        };
        match section.as_str() {
            "mod" if key.trim() == "id" => last.0 = value.trim().trim_matches('"').to_string(),
            "dependencies" => last.1.push(key.trim().trim_matches('"').to_string()),
            _ => {}
        }
    }
    out.retain(|(id, _)| !id.is_empty());
    out
}

/// A folder's mods, each with what it depends on and the scripts it holds (by
/// their place among `names`, the folder's script file names). With no `mod.toml`
/// that names mods, the folder is one mod, `ladder`, of every script.
fn mods_of(toml: Option<&str>, names: &[String]) -> Vec<(String, Vec<String>, Vec<usize>)> {
    let sketched = toml.map(sketched_mods).unwrap_or_default();
    let Some((first, _)) = sketched.first().cloned() else {
        return vec![("ladder".to_string(), Vec::new(), (0..names.len()).collect())];
    };
    let mut out: Vec<(String, Vec<String>, Vec<usize>)> = sketched
        .into_iter()
        .map(|(id, deps)| (id, deps, Vec::new()))
        .collect();
    for (i, name) in names.iter().enumerate() {
        // `<mod>__<name>.pta` is `<mod>`'s; a mod the `mod.toml` does not sketch
        // (the base library) depends on nothing.
        let owner = name
            .split_once("__")
            .map_or(first.as_str(), |(owner, _)| owner);
        match out.iter_mut().find(|(id, _, _)| id == owner) {
            Some(m) => m.2.push(i),
            None => out.push((owner.to_string(), Vec::new(), vec![i])),
        }
    }
    // A mod after the mods it depends on, so their surfaces are there for it.
    let mut ordered: Vec<(String, Vec<String>, Vec<usize>)> = Vec::new();
    while !out.is_empty() {
        let ready = out
            .iter()
            .position(|(_, deps, _)| deps.iter().all(|d| !out.iter().any(|(id, _, _)| id == d)))
            .unwrap_or(0);
        ordered.push(out.remove(ready));
    }
    ordered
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

/// The base library checkout the ladder reads the base packs from [K10a]:
/// `PATINA_MANIFOLD_BASE`, else the `base/` link at `root` (as `engine/` links the
/// engine), when it holds them.
pub fn base_checkout(root: &Path) -> Option<PathBuf> {
    let dir = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("base"));
    dir.join("base-logic/mod.toml").is_file().then_some(dir)
}

/// Every `.ron` file under `dir`, in the order of their paths.
fn ron_files(dir: &Path, out: &mut Vec<PathBuf>) {
    files_ending(dir, ".ron", out);
}

/// Every file under `dir` whose name ends in `ext`, in the order of their paths.
fn files_ending(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            files_ending(&p, ext, out);
        } else if p
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with(ext))
        {
            out.push(p);
        }
    }
}

/// Add what the base library's packs in `base` declare (each `base-*` pack's data,
/// its models' sockets, and the blocks its `data/declarations/blocks.ron` lists), as
/// a build adds what a dependency declares [K10a, K6].
pub fn add_base(assets: &mut Assets, base: &Path) {
    let Ok(read) = std::fs::read_dir(base) else {
        return;
    };
    let mut packs: Vec<PathBuf> = read
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("base-"))
                && p.join("mod.toml").is_file()
        })
        .collect();
    packs.sort();
    for pack in packs {
        let mut files = Vec::new();
        ron_files(&pack.join("data"), &mut files);
        for p in files {
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            let rel = p
                .strip_prefix(&pack)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            patina_manifold::assets::add_data_file(assets, &rel, &text);
        }
        // Its models' sockets (`base:hand_r`) [K6; base-lib-3].
        let mut models = Vec::new();
        files_ending(&pack.join("assets"), ".model.ron", &mut models);
        for p in models {
            if let Ok(text) = std::fs::read_to_string(&p) {
                let rel = p
                    .strip_prefix(&pack)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace('\\', "/");
                patina_manifold::assets::add_model_sockets(assets, &rel, &text);
            }
        }
        let Ok(list) = std::fs::read_to_string(pack.join("data/declarations/blocks.ron")) else {
            continue;
        };
        for file in patina_manifold::block_defs::declared(&list) {
            if let Ok(text) = std::fs::read_to_string(pack.join(&file))
                && let Some(def) = patina_manifold::block_defs::read(&file, &text)
            {
                assets.add_other_block(def);
            }
        }
    }
}

/// Climb the ladder over `files` (everything under `root/examples`), against the base
/// library's packs in `base` [K10a]. With no `backend`, rung 1 alone.
pub fn run(
    root: &Path,
    files: &[PathBuf],
    backend: Option<&Arc<Backend>>,
    base: Option<&Path>,
) -> Ladder {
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
    let mut assets = Assets::parse(
        &std::fs::read_to_string(root.join("examples/assets.txt")).unwrap_or_default(),
    );
    if let Some(base) = base {
        add_base(&mut assets, base);
    }
    // And the engine's blocks, from its content list, as the driver adds them [rung 16].
    if let Some(b) = backend {
        patina_manifold::assets::add_engine(&mut assets, &b.bundle.engine_content);
    }
    let standins = Standins::read(root);
    let base_surfaces = match (backend, base) {
        (Some(b), Some(dir)) => base_surfaces(b, &assets, dir),
        _ => Vec::new(),
    };

    // Example folders: their scripts, their mistakes and their comparisons.
    type Folder = (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>);
    let mut folders: BTreeMap<PathBuf, Folder> = BTreeMap::new();
    for path in files.iter().filter(|p| !rel(p).contains("/decisions/")) {
        let under = |dir: &str| {
            path.parent()
                .and_then(|p| p.file_name())
                .is_some_and(|n| n == dir)
        };
        let in_mistakes = under("mistakes");
        let in_compare = under("compare");
        // Scripts, and mistakes in scripts or in brain files: a brain file is
        // checked both ways, so its mistakes count as a script's do [H2].
        let script = path.extension().is_some_and(|e| e == "pta");
        let data_mistake = in_mistakes && path.extension().is_some_and(|e| e == "ron");
        if !script && !data_mistake {
            continue;
        }
        let folder = if in_mistakes || in_compare {
            path.parent().and_then(Path::parent)
        } else {
            path.parent()
        }
        .unwrap_or(root)
        .to_path_buf();
        let entry = folders.entry(folder).or_default();
        if in_mistakes {
            entry.1.push(path.clone());
        } else if in_compare {
            entry.2.push(path.clone());
        } else {
            entry.0.push(path.clone());
        }
    }

    for (folder, (scripts, mistake_files, comparisons)) in &folders {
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
        for (path, (_, src)) in scripts.iter().zip(&texts) {
            let name = rel(path);
            let parse = parse_file(src);
            match parse.errors.first() {
                Some(e) => {
                    let at = LineIndex::new(src).line_col(e.range.start);
                    ladder
                        .parses
                        .fail
                        .push((name, format!("{}:{} {}", at.line, at.col, e.message)));
                }
                None => ladder.parses.pass.push((name, None)),
            }
        }
        // Rung 1 alone, per comparison.
        for path in comparisons {
            let name = rel(path);
            let src = std::fs::read_to_string(path).unwrap_or_default();
            match parse_file(&src).errors.first() {
                Some(e) => {
                    let at = LineIndex::new(&src).line_col(e.range.start);
                    ladder.parses.fail.push((
                        name.clone(),
                        format!("{}:{} {}", at.line, at.col, e.message),
                    ));
                }
                None => ladder.parses.pass.push((name.clone(), None)),
            }
            ladder.comparisons.push(name);
        }
        let Some(backend) = backend else {
            continue;
        };
        let mut used: BTreeSet<String> = BTreeSet::new();
        let names: Vec<String> = scripts
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        let toml = std::fs::read_to_string(folder.join("mod.toml")).ok();
        let mods = mods_of(toml.as_deref(), &names);
        if mods.len() > 1 {
            ladder.mods.insert(
                rel(folder),
                mods.iter()
                    .map(|(id, deps, _)| (id.clone(), deps.clone()))
                    .collect(),
            );
        }
        // A folder on base: no stand-ins, and every base code pack's surface.
        let on_base = folder
            .file_name()
            .is_some_and(|n| ON_BASE.contains(&n.to_string_lossy().as_ref()));
        if on_base {
            ladder.on_base.push(rel(folder));
        }
        let standins = (!on_base).then_some(&standins);
        // Each mod's surface, once it is built: what the mods that list it see. On
        // base, a dependency on `base` is the base library, whose packs it sees,
        // even where the folder shows a script of the library as a mod of its own.
        let mut surfaces: BTreeMap<String, Interface> = BTreeMap::new();
        let seen_by = |surfaces: &BTreeMap<String, Interface>, deps: &[String]| -> Vec<Interface> {
            let own = deps.iter().filter(|d| !(on_base && *d == "base")).map(|d| {
                surfaces
                    .get(d)
                    .cloned()
                    .unwrap_or_else(|| Interface::empty(d))
            });
            let base = base_surfaces.iter().filter(|_| on_base).cloned();
            own.chain(base).collect()
        };
        // Each mod's assets: the catalog, and the folder's block definitions that
        // are the mod's own.
        let first = mods
            .first()
            .map(|(id, _, _)| id.clone())
            .unwrap_or_default();
        // A `.ron` mistake stands in for the brain file declaring its first key:
        // `swap` is that file's name, and the mistake's name and text.
        // Where a brain file may name script code: the host's places (E12).
        let places = &backend.slots;
        // What the folder's experience declares besides the corpus's catalog: its
        // own `assets.txt`, as its mods' data would (rung 13: the questbook's
        // players carry the currency's purse).
        let folder_assets =
            Assets::parse(&std::fs::read_to_string(folder.join("assets.txt")).unwrap_or_default());
        let assets_with = |id: &str, swap: Option<(&str, &str, &str)>| {
            let mut own = assets.clone();
            for (key, kind) in folder_assets.iter() {
                own.add(kind, key);
            }
            for def in block_defs(folder, id, &first) {
                own.add_block(def);
            }
            for (name, text) in brain_files(folder, id, &first) {
                match swap {
                    Some((out, mistake, src)) if out == name => {
                        own.add_brain_data(patina_manifold::brain_defs::read(mistake, src, places));
                    }
                    _ => {
                        own.add_brain_data(patina_manifold::brain_defs::read(&name, &text, places))
                    }
                }
            }
            patina_manifold::brain_defs::add_engine_kinds(&mut own);
            own
        };
        let assets_of = |id: &str| assets_with(id, None);
        // The folder's data files, its first mod's: a folder of one mod names its
        // keys `game:`, the corpus's own namespace.
        let data_files = data_kind_files(folder);
        let data_of = |id: &str| -> Vec<(String, String)> {
            if id != first {
                return Vec::new();
            }
            data_files
                .iter()
                .map(|(_, p, t)| (p.clone(), t.clone()))
                .collect()
        };
        let namespace = |id: &str| (id == "ladder").then_some("game");
        for (id, deps, held) in &mods {
            let assets = assets_of(id);
            let texts: Vec<(String, String)> = held.iter().map(|&i| texts[i].clone()).collect();
            let scripts: Vec<&PathBuf> = held.iter().map(|&i| &scripts[i]).collect();
            let parsed_all = texts
                .iter()
                .all(|(_, src)| parse_file(src).errors.is_empty());
            let seen = seen_by(&surfaces, deps);
            // Rungs 2 and 4: the mod whole, or, where scripts are alternatives,
            // each in a mod of its own.
            let (whole, with, surface) = build_mod(
                backend,
                &assets,
                standins,
                &texts,
                &data_of(id),
                namespace(id),
                id,
                &seen,
            );
            surfaces.insert(id.clone(), surface);
            used.extend(with);
            for (i, (path, (mod_path, src))) in scripts.iter().zip(&texts).enumerate() {
                let name = rel(path);
                let alone = mod_for(&texts, i);
                let built = if alone.len() == texts.len() {
                    None
                } else {
                    let (built, with, _) = build_mod(
                        backend,
                        &assets,
                        standins,
                        &alone,
                        &data_of(id),
                        namespace(id),
                        id,
                        &seen,
                    );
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
        }
        // Rung 3: each mistake in its mod, in place of its script. Its mod is the
        // one whose script declares its components (the folder's first when none
        // does, as for a script the parser cannot read yet).
        for m in mistake_files {
            let name = rel(m);
            let src = std::fs::read_to_string(m).unwrap_or_default();
            let want = Expected::read(
                &std::fs::read_to_string(m.with_extension("expect.json")).unwrap_or_default(),
            );
            // A mistake in a brain file stands in for the folder's file that
            // declares the same first key, in that file's mod, beside every script
            // of it [H2].
            let in_data = m.extension().is_some_and(|e| e == "ron");
            let mistake_name = m
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let replaced = in_data
                .then(|| {
                    let key = first_key(&mistake_name, &src)?;
                    mods.iter().find_map(|(id, _, _)| {
                        brain_files(folder, id, &first)
                            .into_iter()
                            .find(|(n, t)| first_key(n, t).as_deref() == Some(key.as_str()))
                            .map(|(n, _)| (id.clone(), n))
                    })
                })
                .flatten();
            // A mistake in a file of a kind of data stands in for the folder's file
            // whose root has the same id [Q2].
            let data_swap: Option<(String, String)> = (in_data && replaced.is_none())
                .then(|| {
                    let want = root_id(&src)?;
                    data_files
                        .iter()
                        .find(|(_, _, t)| root_id(t).as_deref() == Some(want.as_str()))
                        .map(|(n, p, _)| (n.clone(), p.clone()))
                })
                .flatten();
            let declares = components_of(&src);
            let shares = |t: &str| components_of(t).iter().any(|c| declares.contains(c));
            let (id, deps, held) = mods
                .iter()
                .find(|(id, _, held)| match &replaced {
                    Some((owner, _)) => owner == id,
                    None => held.iter().any(|&i| shares(&texts[i].1)),
                })
                .or_else(|| {
                    mods.iter().find(|(id, _, _)| {
                        toml.as_deref()
                            .map(sketched_mods)
                            .is_some_and(|s| s.first().is_some_and(|(first, _)| first == id))
                    })
                })
                .unwrap_or(&mods[0]);
            let mut mod_texts: Vec<(String, String)> = held
                .iter()
                .map(|&i| &texts[i])
                .filter(|(_, t)| in_data || !shares(t))
                .cloned()
                .collect();
            let path = if let Some((_, data_path)) = &data_swap {
                format!("data/{data_path}")
            } else if in_data {
                mistake_name.clone()
            } else {
                let path = "scripts/mistake.pta".to_string();
                mod_texts.push((path.clone(), src.clone()));
                path
            };
            let seen = seen_by(&surfaces, deps);
            let assets = match &replaced {
                Some((_, out)) => assets_with(id, Some((out.as_str(), &mistake_name, &src))),
                None => assets_of(id),
            };
            let mut data = data_of(id);
            if let Some((_, data_path)) = &data_swap {
                for (p, t) in &mut data {
                    if p == data_path {
                        *t = src.clone();
                    }
                }
            }
            let (built, with, _) = build_mod(
                backend,
                &assets,
                standins,
                &mod_texts,
                &data,
                namespace(id),
                id,
                &seen,
            );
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
             strategy\"). Each example folder is compiled as one mod (or as the mods listed under \
             \"mods\" below), against the assets in `examples/assets.txt`. A rung's count only goes up: `cargo run -p patina-corpus -- \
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
        if !self.mods.is_empty() {
            let _ = writeln!(out, "\n## mods\n");
            let _ = writeln!(
                out,
                "These folders hold more than one mod: their `mod.toml` says which, and a script \
                 named `<mod>__<name>.pta` belongs to `<mod>` (the others to the first mod). Each \
                 mod is built on its own, against the `pub` surface of the mods it lists as \
                 dependencies and nothing else of them, and a script counts as compiling when its \
                 own mod links, whatever the folder's other mods do:\n"
            );
            for (folder, mods) in &self.mods {
                let list: Vec<String> = mods
                    .iter()
                    .map(|(id, deps)| match deps.as_slice() {
                        [] => format!("`{id}`"),
                        deps => format!("`{id}` (depends on `{}`)", deps.join("`, `")),
                    })
                    .collect();
                let _ = writeln!(out, "- `{folder}`: {}", list.join(", "));
            }
        }
        if !self.comparisons.is_empty() {
            let _ = writeln!(out, "\n## comparisons\n");
            let _ = writeln!(
                out,
                "These scripts, in a folder's `compare/`, show an option a decision rejected, \
                 written out to compare with what the language does. They count on rung 1 alone: \
                 they parse, and are not checked or compiled:\n"
            );
            for name in &self.comparisons {
                let _ = writeln!(out, "- `{name}`");
            }
        }
        if !self.on_base.is_empty() {
            let _ = writeln!(out, "\n## on base\n");
            let _ = writeln!(
                out,
                "These folders are built on the base library's code: each sees the `pub` surface \
                 of every base code pack in the `base` checkout, with no stand-in:\n"
            );
            for folder in &self.on_base {
                let _ = writeln!(out, "- `{folder}`");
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

#[cfg(test)]
mod tests {
    use super::{first_key, is_brain_file, mods_of, sketched_mods};

    #[test]
    fn a_brain_files_mistake_is_matched_by_its_first_key() {
        assert!(is_brain_file("magpie.brain.ron"));
        assert!(is_brain_file("magpie.memories.ron"));
        assert!(!is_brain_file("nightbloom.block.ron"));
        let brain = "// a brain
Brain(id: \"game:magpie\", memories: [])
StateTree(id: \"game:t\", root: State(name: \"s\"))";
        assert_eq!(
            first_key("m.brain.ron", brain).as_deref(),
            Some("game:magpie")
        );
        let tree_first =
            "[StateTree(id: \"game:t\", root: State(name: \"s\")), Brain(id: \"game:b\")]";
        assert_eq!(
            first_key("m.brain.ron", tree_first).as_deref(),
            Some("game:t")
        );
        assert_eq!(first_key("q.ron", "Chapter(title: \"x\")"), None);
    }

    /// The sketchbook's `mod.toml` for a folder of several mods: one after another.
    const SKETCH: &str = "# frostcraft/mod.toml
[mod]
id = \"frostcraft\"
version = \"1.4.0\"

[dependencies]
base = \"0.3\"              # Freezable lives here
# no beltworks: Frostcraft has never heard of it

# beltworks/mod.toml
[mod]
id = \"beltworks\"
version = \"2.1.0\"

[dependencies]
base = \"0.3\"
";

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_mod_toml_names_its_mods_and_what_each_depends_on() {
        assert_eq!(
            sketched_mods(SKETCH),
            [
                ("frostcraft".to_string(), vec!["base".to_string()]),
                ("beltworks".to_string(), vec!["base".to_string()]),
            ]
        );
        // A manifest of the build's own kind names no `[mod]`: one mod, as before.
        assert_eq!(sketched_mods("[package]\nid = \"door\"\n"), []);
    }

    #[test]
    fn a_script_belongs_to_the_mod_its_name_says_or_to_the_first() {
        let scripts = names(&[
            "base__freezable.pta",
            "beltworks__conveyor.pta",
            "frost_nova.pta",
        ]);
        // The base library is in no `[mod]`: it depends on nothing, and is built
        // before the mods that list it.
        assert_eq!(
            mods_of(Some(SKETCH), &scripts),
            [
                ("base".to_string(), vec![], vec![0]),
                ("frostcraft".to_string(), vec!["base".to_string()], vec![2]),
                ("beltworks".to_string(), vec!["base".to_string()], vec![1]),
            ]
        );
        // No `mod.toml`, or one that sketches no mod: the folder is one mod.
        for toml in [None, Some("[package]\nid = \"door\"\n")] {
            assert_eq!(
                mods_of(toml, &scripts),
                [("ladder".to_string(), vec![], vec![0, 1, 2])]
            );
        }
        // Mods that list each other are still each built, once.
        let ring = "[mod]\nid = \"a\"\n[dependencies]\nb = \"1\"\n[mod]\nid = \"b\"\n[dependencies]\na = \"1\"\n";
        let built = mods_of(Some(ring), &names(&["a.pta", "b__x.pta"]));
        assert_eq!(built.len(), 2);
        assert_eq!(built[0].2, [0]);
        assert_eq!(built[1].2, [1]);
    }
}
