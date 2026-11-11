//! The incremental database (docs/compiler-architecture.md, "The database: queries with
//! early cutoff").
//!
//! Inputs are the mod's files; every stage is a memoised query keyed by what it reads:
//!
//! | Query | Keyed by | So that |
//! |---|---|---|
//! | parse | the file's text | an unchanged file is not reparsed |
//! | items | the file's path and text | |
//! | check | the body's text and its component's signature shape | an edit to one body checks only that body |
//! | lower | the checked body and where it starts | an unchanged body is not lowered again |
//!
//! A checked body is stored relative to its own start, so text added above a handler
//! reuses its check. Linking a module from cached functions is cheap; the wasm and
//! component encoders run on every build.
//!
//! The same database serves `patina watch` and, later, the language server.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use patina_ir::lower::{Lowered, lower_handler};
use patina_ir::{SourceFile, frame};
use patina_manifold::{Backend, LinkInput, Linked, package::ShapeLedger, screens};
use patina_sema::{ComponentSig, Diagnostic, FileItems, TypedBody, check_handler, file_items};
use patina_syntax::{LineIndex, Parse, ast, parse_file};

mod sha;
pub use sha::sha256;

fn hash<T: Hash + ?Sized>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// A component's signature without positions: what a body's check depends on.
fn signature_shape(c: &ComponentSig) -> u64 {
    let vars: Vec<_> = c
        .vars
        .iter()
        .map(|v| (&v.name, v.ty, v.audience, &v.init))
        .collect();
    let handlers: Vec<_> = c
        .handlers
        .iter()
        .map(|h| {
            (
                &h.qualified,
                h.params
                    .iter()
                    .map(|p| (&p.name, p.ty, p.filter))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    hash(&(&c.name, vars, handlers))
}

/// How much a build recomputed: what the early cutoff saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub parsed: usize,
    pub checked: usize,
    pub checks_reused: usize,
    pub lowered: usize,
    pub lowers_reused: usize,
}

struct CheckedBody {
    /// Ranges relative to the handler's start.
    body: TypedBody,
    diagnostics: Vec<Diagnostic>,
}

/// The result of a build.
pub struct Build {
    /// Every diagnostic, files in order. A build with an error has no `linked`.
    pub diagnostics: Vec<Diagnostic>,
    pub linked: Option<Linked>,
    pub stats: Stats,
    /// The persist versions after this build (keep it only when the build links).
    pub ledger: ShapeLedger,
}

impl Build {
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(Diagnostic::is_error)
    }
}

pub struct Db {
    pub backend: Arc<Backend>,
    prelude: patina_host::Prelude,
    /// Scripts by path relative to the mod root (`scripts/counter.pta`).
    files: BTreeMap<String, String>,
    /// Screen and HUD files by path (`assets/ui/hud/counter.ui.ron`).
    screens: BTreeMap<String, String>,
    parses: HashMap<u64, Arc<Parse>>,
    items: HashMap<u64, Arc<FileItems>>,
    checks: HashMap<u64, Arc<CheckedBody>>,
    lowers: HashMap<u64, Arc<Lowered>>,
}

impl Db {
    pub fn new(backend: Arc<Backend>) -> Self {
        Db {
            prelude: backend.prelude(),
            backend,
            files: BTreeMap::new(),
            screens: BTreeMap::new(),
            parses: HashMap::new(),
            items: HashMap::new(),
            checks: HashMap::new(),
            lowers: HashMap::new(),
        }
    }

    pub fn set_file(&mut self, path: &str, text: String) {
        self.files.insert(path.to_string(), text);
    }

    pub fn set_screen(&mut self, path: &str, text: String) {
        self.screens.insert(path.to_string(), text);
    }

    pub fn remove_file(&mut self, path: &str) {
        self.files.remove(path);
        self.screens.remove(path);
    }

    pub fn file(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    pub fn screen(&self, path: &str) -> Option<&str> {
        self.screens.get(path).map(String::as_str)
    }

    fn parse(&mut self, text: &str, stats: &mut Stats) -> Arc<Parse> {
        let key = hash(text);
        if let Some(p) = self.parses.get(&key) {
            return Arc::clone(p);
        }
        stats.parsed += 1;
        let p = Arc::new(parse_file(text));
        self.parses.insert(key, Arc::clone(&p));
        p
    }

    fn file_items(&mut self, path: &str, text: &str, parse: &Parse) -> Arc<FileItems> {
        let key = hash(&(path, text));
        if let Some(i) = self.items.get(&key) {
            return Arc::clone(i);
        }
        let i = Arc::new(file_items(path, &parse.tree, &self.prelude));
        self.items.insert(key, Arc::clone(&i));
        i
    }

    /// Check and build the mod `mod_id`. `ledger` holds the persist versions so far.
    pub fn build(&mut self, mod_id: &str, ledger: &ShapeLedger) -> Build {
        let mut stats = Stats::default();
        let mut diagnostics = Vec::new();
        let paths: Vec<String> = self.files.keys().cloned().collect();
        let mut parsed = Vec::new();
        let mut components: Vec<ComponentSig> = Vec::new();
        for path in &paths {
            let text = self.files[path].clone();
            let parse = self.parse(&text, &mut stats);
            for e in &parse.errors {
                diagnostics
                    .push(Diagnostic::error("P0101", e.range, e.message.clone()).in_file(path));
            }
            let items = self.file_items(path, &text, &parse);
            diagnostics.extend(items.diagnostics.iter().cloned().map(|d| d.in_file(path)));
            for c in &items.components {
                if let Some(first) = components.iter().find(|x| x.name == c.name) {
                    diagnostics.push(
                        Diagnostic::error(
                            "P0404",
                            c.name_range,
                            format!("`{}` is declared twice", c.name),
                        )
                        .help(format!("the first is in {}", first.file))
                        .in_file(path),
                    );
                    continue;
                }
                components.push(c.clone());
            }
            parsed.push((path.clone(), text, parse));
        }

        // Bodies: checked per handler, reused when neither the body nor its component's
        // signature changed.
        let mut bodies: Vec<(usize, usize, TypedBody, String)> = Vec::new();
        for (ci, comp) in components.iter().enumerate() {
            let Some((_, text, parse)) = parsed.iter().find(|(p, ..)| *p == comp.file) else {
                continue;
            };
            let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
                continue;
            };
            let Some(syntax) = sf
                .components()
                .find(|c| c.name().is_some_and(|n| n.text == comp.name))
            else {
                continue;
            };
            let members: Vec<_> = syntax.members().collect();
            let shape = signature_shape(comp);
            for (hi, h) in comp.handlers.iter().enumerate() {
                let Some(ast::Member::Handler(hs)) = members.get(h.member_index).copied() else {
                    continue;
                };
                let start = hs.range().start;
                let body_text = &text[hs.range().start as usize..hs.range().end as usize];
                let key = hash(&(shape, &h.qualified, body_text));
                let cached = match self.checks.get(&key) {
                    Some(c) => {
                        stats.checks_reused += 1;
                        Arc::clone(c)
                    }
                    None => {
                        stats.checked += 1;
                        let checked = check_handler(comp, h, hs, &self.prelude);
                        let c = Arc::new(CheckedBody {
                            body: checked.body.shifted(-i64::from(start)),
                            diagnostics: checked
                                .diagnostics
                                .into_iter()
                                .map(|d| d.shifted(-i64::from(start)))
                                .collect(),
                        });
                        self.checks.insert(key, Arc::clone(&c));
                        c
                    }
                };
                diagnostics.extend(
                    cached
                        .diagnostics
                        .iter()
                        .cloned()
                        .map(|d| d.shifted(i64::from(start)).in_file(&comp.file)),
                );
                bodies.push((
                    ci,
                    hi,
                    cached.body.shifted(i64::from(start)),
                    comp.file.clone(),
                ));
            }
        }

        // Screens bind only real, synced state.
        for (path, text) in &self.screens {
            diagnostics.extend(screens::check(path, text, mod_id, &components));
        }

        let mut ledger = ledger.clone();
        if diagnostics.iter().any(Diagnostic::is_error) {
            return Build {
                diagnostics,
                linked: None,
                stats,
                ledger,
            };
        }

        // Lowering, per body, reused when the body and its place are the same.
        let files: Vec<SourceFile> = parsed
            .iter()
            .map(|(path, text, _)| SourceFile {
                path: path.clone(),
                sha256: sha256(text.as_bytes()),
                library: false,
            })
            .collect();
        let mut lowered = Vec::new();
        for (ci, hi, body, file) in &bodies {
            let file_ix = parsed.iter().position(|(p, ..)| p == file).unwrap_or(0) as u32;
            let (_, text, _) = &parsed[file_ix as usize];
            let index = LineIndex::new(text);
            let at = index.line_col(body.range.start);
            let layout = frame::layout(&components[*ci]);
            let key = hash(&(body, at.line, at.col, file_ix, &layout));
            let l = match self.lowers.get(&key) {
                Some(l) => {
                    stats.lowers_reused += 1;
                    Arc::clone(l)
                }
                None => {
                    stats.lowered += 1;
                    let l = Arc::new(lower_handler(body, &layout, &index, file_ix));
                    self.lowers.insert(key, Arc::clone(&l));
                    l
                }
            };
            lowered.push((*ci, *hi, l));
        }

        // Persist versions: each part's saved shape (O5).
        let mut versions = BTreeMap::new();
        for c in &components {
            for part in patina_manifold::decls::parts(c) {
                let shape: Vec<String> = part
                    .vars
                    .iter()
                    .map(|&i| format!("{}:{}", c.vars[i].name, c.vars[i].ty))
                    .collect();
                let v = ledger.version(&part.local_id, &shape.join(","));
                versions.insert(part.local_id.clone(), v);
            }
        }
        let persist = |part: &str| versions.get(part).copied().unwrap_or(1);
        let input = LinkInput {
            mod_id,
            files,
            components: &components,
            handlers: lowered
                .iter()
                .map(|(c, h, l)| (*c, *h, l.as_ref()))
                .collect(),
            persist: &persist,
        };
        match self.backend.link(&input) {
            Ok(linked) => Build {
                diagnostics,
                linked: Some(linked),
                stats,
                ledger,
            },
            Err(e) => {
                diagnostics.push(Diagnostic::error(
                    "P0990",
                    patina_syntax::TextRange::default(),
                    format!("the compiler could not build this mod (a compiler bug): {e}"),
                ));
                Build {
                    diagnostics,
                    linked: None,
                    stats,
                    ledger,
                }
            }
        }
    }
}
