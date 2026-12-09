//! Interface text, as a mod's build writes it and as another toolchain might: the
//! inputs of `patina interface check` ([`patina_db::check_interface`]) and of a
//! dependent's build, which reads a dependency's interface ([`Interface::read_section`]).
//!
//! The corpus ([`corpus`]) is every interface the toy's conformance programs of several
//! mods build (`conformance/mods/`), each with a mod that depends on it, and the
//! examples of the format's specification (`docs/reference/interfaces.md`). [`mutate`]
//! changes the header (another producer, another version, a key dropped, given twice
//! or unknown) or the declarations, as the never-crash mutations change a script.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::Db;
use patina_sema::interface::Interface;
use patina_toy::ToyHost;

use crate::corpus;
use crate::mutate;
use crate::rng::Rng;

/// A mod that uses an interface: its id, its script, which of its dependencies are
/// optional, and the interfaces of the others it uses.
#[derive(Clone, Debug)]
pub struct Dependent {
    pub id: String,
    pub text: String,
    pub optional: BTreeSet<String>,
    pub others: Vec<Interface>,
}

/// An interface of the corpus: the mod it is of, its section's text, and a mod that
/// depends on it, when one does.
#[derive(Clone, Debug)]
pub struct Case {
    pub module: String,
    pub text: String,
    pub dependent: Option<Dependent>,
}

/// The interfaces mutations start from, and the words their mutations use.
pub struct Corpus {
    pub cases: Vec<Case>,
    pub words: Vec<String>,
}

fn toy() -> Arc<dyn HostBackend> {
    ToyHost.backend()
}

/// A database on the toy host for a mod whose script is `text`, which uses `deps`,
/// some optional.
fn db(text: &str, deps: Vec<Interface>, optional: BTreeSet<String>) -> Db {
    let mut db = Db::new(toy());
    db.set_interfaces(deps);
    db.set_optional_deps(optional);
    db.set_file("scripts/main.pta", text.to_string());
    db
}

/// The interfaces of one program of several mods, each with the first mod that uses
/// it.
fn of_program(src: &str, out: &mut Vec<Case>) {
    let Ok(specs) = patina_toy::mods::parse(src) else {
        return;
    };
    let mut built: BTreeMap<String, Interface> = BTreeMap::new();
    for spec in &specs {
        let deps: Vec<Interface> = spec
            .deps
            .keys()
            .filter_map(|d| built.get(d).cloned())
            .collect();
        let optional = spec
            .deps
            .iter()
            .filter(|(_, o)| **o)
            .map(|(d, _)| d.clone())
            .collect();
        let mut db = db(&spec.text, deps, optional);
        let _ = db.build(&spec.id, &ShapeLedger::default());
        built.insert(spec.id.clone(), db.interface(&spec.id));
    }
    for (id, iface) in &built {
        let dependent = specs
            .iter()
            .find(|s| s.deps.contains_key(id))
            .map(|s| Dependent {
                id: s.id.clone(),
                text: s.text.clone(),
                optional: s
                    .deps
                    .iter()
                    .filter(|(_, o)| **o)
                    .map(|(d, _)| d.clone())
                    .collect(),
                others: s
                    .deps
                    .keys()
                    .filter(|d| *d != id)
                    .filter_map(|d| built.get(d).cloned())
                    .collect(),
            });
        out.push(Case {
            module: id.clone(),
            text: String::from_utf8_lossy(&iface.to_section()).into_owned(),
            dependent,
        });
    }
}

/// The core's interface corpus, made once.
pub fn corpus() -> &'static Corpus {
    static CORPUS: OnceLock<Corpus> = OnceLock::new();
    CORPUS.get_or_init(|| {
        let root = crate::root();
        let mut cases = Vec::new();
        let dir = root.join("conformance/mods");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .expect("conformance/mods")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "pta"))
            .collect();
        files.sort();
        for p in files {
            if let Ok(src) = std::fs::read_to_string(&p) {
                of_program(&src, &mut cases);
            }
        }
        let spec = std::fs::read_to_string(root.join("docs/reference/interfaces.md"))
            .expect("the interface format's specification");
        for block in corpus::fenced(&spec, "```text") {
            if block.starts_with("patina-interface") {
                cases.push(Case {
                    module: "belts".into(),
                    text: block,
                    dependent: None,
                });
            }
        }
        assert!(cases.len() >= 20, "the interface corpus: {}", cases.len());
        let mut words = BTreeSet::new();
        for c in &cases {
            for t in patina_syntax::lex::lex(&c.text) {
                if !t.text.trim().is_empty() && t.text.len() < 40 {
                    words.insert(t.text);
                }
            }
        }
        Corpus {
            cases,
            words: words.into_iter().collect(),
        }
    })
}

/// Producers a header may name: Patina's own and another toolchain's.
const PRODUCERS: &[&str] = &[
    "patina/0.0.0",
    "cargo-mod/0.3.1",
    "cargo-mod",
    "zig-mod/1.0.0",
    "/",
    "patina/",
    "x/y/z",
];

/// A changed header line: another producer, version, edition or namespace, a key
/// dropped, doubled or unknown, or a word of nonsense.
fn header(r: &mut Rng, line: &str) -> String {
    let mut words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
    match r.below(8) {
        0 | 1 => {
            let p = *r.pick(PRODUCERS);
            for w in &mut words {
                if w.starts_with("producer=") {
                    *w = format!("producer={p}");
                }
            }
        }
        2 => {
            if words.len() > 1 {
                words[1] = r
                    .pick(&["1", "3", "5", "02", "2.0", "", "99999999999999999999"])
                    .to_string();
            }
        }
        3 if words.len() > 2 => {
            let i = 2 + r.index(words.len() - 2);
            words.remove(i);
        }
        4 if words.len() > 2 => {
            let i = 2 + r.index(words.len() - 2);
            let w = words[i].clone();
            words.push(w);
        }
        5 => words.push(
            r.pick(&["owner=me", "x", "=", "ns=", "edition=1999"])
                .to_string(),
        ),
        6 => {
            for w in &mut words {
                if let Some(v) = w.strip_prefix("ns=") {
                    *w = format!("ns={}", r.pick(&["", "other", "a b", "ns", v]));
                }
            }
        }
        _ => {
            let at = r.index(line.len() + 1);
            return line.get(..at).unwrap_or(line).to_string();
        }
    }
    words.join(" ")
}

/// A mutation of interface `text`: its header changed, its declarations mutated as a
/// script is (often written by another toolchain), or the whole text mutated.
pub fn mutate(r: &mut Rng, text: &str, words: &[String], other: &str) -> String {
    let (head, body) = text.split_once('\n').unwrap_or((text, ""));
    let foreign = |r: &mut Rng, head: &str| {
        let line = head.replace("producer=patina/", "producer=patina-x/");
        if r.chance(1, 2) {
            line.replacen("producer=patina-x", "producer=cargo-mod", 1)
        } else {
            line.replace("producer=patina-x/", "producer=patina/")
        }
    };
    match r.below(8) {
        0 | 1 => format!("{}\n{body}", header(r, head)),
        2 => format!("{}\n{body}", foreign(r, head)),
        3..=5 => {
            let h = foreign(r, head);
            let (_, other_body) = other.split_once('\n').unwrap_or(("", other));
            format!("{h}\n{}", mutate::mutate(r, body, words, other_body))
        }
        6 => mutate::mutate(r, text, words, other),
        _ => text.to_string(),
    }
}

/// `text`, mod `module`'s interface, checked as `patina interface check` checks it on
/// the toy host and on the net host, read as a dependent reads it, and the dependent
/// built against it. Nothing may panic or hang.
pub fn stage(module: &str, text: &str, dependent: Option<&Dependent>) -> Result<(), String> {
    let net: Arc<dyn HostBackend> = patina_net::NetHost.backend();
    for backend in [toy(), net] {
        let _ = patina_db::check_interface(backend, "interface.pta", module, text.as_bytes());
    }
    let Ok(iface) = Interface::read_section(module, text.as_bytes()) else {
        return Ok(());
    };
    if let Some(d) = dependent {
        let mut deps = d.others.clone();
        deps.push(iface);
        let mut db = db(&d.text, deps, d.optional.clone());
        let _ = db.build(&d.id, &ShapeLedger::default());
    }
    Ok(())
}
