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

use patina_ir::lower::{Lowered, lower_body};
use patina_ir::{SourceFile, frame};
use patina_manifold::{Backend, BodyRef, LinkInput, Linked, package::ShapeLedger, screens};
use patina_sema::{
    Assets, BodySyntax, CheckCx, ComponentSig, Diagnostic, FileItems, HostPrelude, ItemCx,
    TypedBody, check_body, file_items,
};
use patina_syntax::{LineIndex, Parse, ast, parse_file};

pub mod reload;
mod sha;
pub use reload::ReloadShape;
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
    let settings: Vec<_> = c
        .settings
        .iter()
        .map(|s| (&s.name, s.ty, &s.init, &s.init_text, s.plain_number))
        .collect();
    let needs: Vec<_> = c.needs.iter().map(|n| (&n.name, &n.component)).collect();
    let events: Vec<_> = c.events.iter().map(|e| &e.name).collect();
    let fns: Vec<_> = c
        .fns
        .iter()
        .map(|f| {
            (
                &f.qualified,
                f.public,
                f.ret,
                f.waits,
                f.params.iter().map(|p| (&p.name, p.ty)).collect::<Vec<_>>(),
            )
        })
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
    // What an upgrade reads from older copies comes from the shape ledger.
    let olds = c.upgrade.as_ref().map(|u| (&u.old, &u.old_fields));
    hash(&(&c.name, vars, settings, needs, events, fns, handlers, olds))
}

/// A type as the shape ledger spells it (`int`, `time`), for what an upgrade can
/// read: the plain types a saved copy carries.
fn ledger_type(name: &str) -> Option<patina_sema::Ty> {
    use patina_sema::Ty;
    Some(match name {
        "int" => Ty::Int,
        "float" => Ty::Float,
        "bool" => Ty::Bool,
        "time" => Ty::Time,
        "angle" => Ty::Angle,
        "string" => Ty::Str,
        "text" => Ty::Text,
        _ => return None,
    })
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
    prelude: HostPrelude,
    /// The assets the mod can name (its own and its dependencies').
    assets: Assets,
    /// The platform nodes the mod's own operations use (`[permissions] uses`).
    uses: Vec<String>,
    /// Scripts by path relative to the mod root (`scripts/counter.pta`).
    files: BTreeMap<String, String>,
    /// Screen and HUD files by path (`assets/ui/hud/counter.ui.ron`).
    screens: BTreeMap<String, String>,
    parses: HashMap<u64, Arc<Parse>>,
    items: HashMap<u64, Arc<FileItems>>,
    checks: HashMap<u64, Arc<CheckedBody>>,
    lowers: HashMap<u64, Arc<Lowered>>,
    /// The shape of the last build that linked: what a watched game runs.
    last: Option<ReloadShape>,
}

impl Db {
    pub fn new(backend: Arc<Backend>) -> Self {
        Db {
            prelude: backend.prelude(),
            assets: Assets::default(),
            uses: Vec::new(),
            backend,
            files: BTreeMap::new(),
            screens: BTreeMap::new(),
            parses: HashMap::new(),
            items: HashMap::new(),
            checks: HashMap::new(),
            lowers: HashMap::new(),
            last: None,
        }
    }

    /// What the game runs, for the next build's reload check: the shape of the last
    /// build that linked (`patina watch` and the studio keep it), else what the
    /// ledger last recorded.
    pub fn set_running(&mut self, shape: Option<ReloadShape>) {
        self.last = shape;
    }

    pub fn set_file(&mut self, path: &str, text: String) {
        self.files.insert(path.to_string(), text);
    }

    /// The assets the mod can name: every key with its kind.
    pub fn set_assets(&mut self, assets: Assets) {
        if assets != self.assets {
            self.assets = assets;
            self.items.clear();
            self.checks.clear();
        }
    }

    /// The platform nodes the mod's own operations use (`mod.toml`'s `[permissions]
    /// uses`), declared with the mod.
    pub fn set_uses(&mut self, uses: Vec<String>) {
        self.uses = uses;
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

    fn file_items(
        &mut self,
        path: &str,
        text: &str,
        parse: &Parse,
        amounts: &[String],
        prelude: &HostPrelude,
    ) -> Arc<FileItems> {
        let enums: Vec<(&String, &Vec<String>)> =
            prelude.enums.iter().map(|e| (&e.name, &e.cases)).collect();
        let key = hash(&(path, text, amounts, enums));
        if let Some(i) = self.items.get(&key) {
            return Arc::clone(i);
        }
        let i = Arc::new(file_items(
            path,
            &parse.tree,
            &ItemCx {
                prelude,
                assets: &self.assets,
                src: text,
                amounts,
            },
        ));
        self.items.insert(key, Arc::clone(&i));
        i
    }

    /// Check and build the mod `mod_id`. `ledger` holds the persist versions so far.
    pub fn build(&mut self, mod_id: &str, ledger: &ShapeLedger) -> Build {
        let ledger_before = ledger;
        let mut stats = Stats::default();
        let mut diagnostics = Vec::new();
        let paths: Vec<String> = self.files.keys().cloned().collect();
        let mut parsed = Vec::new();
        let mut components: Vec<ComponentSig> = Vec::new();
        // Every file's amount types first: each file's items see every amount.
        let mut amounts: Vec<String> = Vec::new();
        let mut parses = Vec::new();
        let mut amount_ranges: Vec<(String, patina_syntax::TextRange, String)> = Vec::new();
        // The mod's enums join the prelude's: every file sees them.
        let mut prelude = self.prelude.clone();
        for path in &paths {
            let text = self.files[path].clone();
            let parse = self.parse(&text, &mut stats);
            amounts.extend(patina_sema::items::amounts_of(&parse.tree));
            prelude
                .enums
                .extend(patina_sema::items::enums_of(&parse.tree));
            parses.push((path, text, parse));
        }
        for (path, text, parse) in parses {
            for e in &parse.errors {
                diagnostics
                    .push(Diagnostic::error("P0101", e.range, e.message.clone()).in_file(path));
            }
            let items = self.file_items(path, &text, &parse, &amounts, &prelude);
            diagnostics.extend(items.diagnostics.iter().cloned().map(|d| d.in_file(path)));
            for a in &items.amounts {
                amount_ranges.push((a.name.clone(), a.name_range, path.clone()));
            }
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

        // Bodies: checked per handler and function, reused when neither the body nor
        // the mod's signatures changed.
        // Which functions wait: theirs and their callers' [M3].
        patina_sema::items::mark_waits(&mut components);

        // Persist versions: each part's saved shape (O5), its types by name. An
        // upgrade reads what earlier versions saved, typed by the newest of them that
        // had each var.
        let mut ledger = ledger.clone();
        let mut versions = BTreeMap::new();
        let mut olds: Vec<Vec<(String, patina_sema::Ty)>> = Vec::new();
        {
            let names = CheckCx {
                components: &components,
                prelude: &prelude,
                assets: &self.assets,
                amounts: &amounts,
            };
            for c in &components {
                let mut fields: Vec<(String, patina_sema::Ty)> = Vec::new();
                for part in patina_manifold::decls::parts(c) {
                    let shape: Vec<String> = part
                        .vars
                        .iter()
                        .map(|&i| {
                            let (name, ty, _) = part.member(c, i);
                            format!("{name}:{}", ty.name(&names))
                        })
                        .collect();
                    let v = ledger.version(&part.local_id, &shape.join(","));
                    versions.insert(part.local_id.clone(), v);
                    if part.settings {
                        continue;
                    }
                    for (_, old) in ledger
                        .rows(&part.local_id)
                        .iter()
                        .rev()
                        .filter(|(pv, _)| *pv < v)
                    {
                        for field in old.split(',').filter(|f| !f.is_empty()) {
                            let Some((n, t)) = field.split_once(':') else {
                                continue;
                            };
                            if fields.iter().any(|(f, _)| f == n) {
                                continue;
                            }
                            if let Some(t) = ledger_type(t) {
                                fields.push((n.to_string(), t));
                            }
                        }
                    }
                }
                fields.sort_by(|a, b| a.0.cmp(&b.0));
                olds.push(fields);
            }
        }
        for (c, fields) in components.iter_mut().zip(olds) {
            if let Some(u) = &mut c.upgrade {
                u.old_fields = fields;
            }
        }
        let enum_shape: Vec<(&String, &Vec<String>)> =
            prelude.enums.iter().map(|e| (&e.name, &e.cases)).collect();
        let mod_shape = hash(&(
            components.iter().map(signature_shape).collect::<Vec<_>>(),
            &amounts,
            enum_shape,
        ));
        let mut bodies: Vec<(usize, BodyRef, TypedBody, String)> = Vec::new();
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
            let mut todo = Vec::new();
            for (hi, h) in comp.handlers.iter().enumerate() {
                if let Some(ast::Member::Handler(hs)) = members.get(h.member_index).copied() {
                    todo.push((
                        BodyRef::Handler(hi),
                        BodySyntax::Handler(hi, hs),
                        hs.range(),
                        h.qualified.clone(),
                    ));
                }
            }
            for (fi, f) in comp.fns.iter().enumerate() {
                if let Some(ast::Member::Fn(fs)) = members.get(f.member_index).copied() {
                    todo.push((
                        BodyRef::Fn(fi),
                        BodySyntax::Fn(fi, fs),
                        fs.range(),
                        f.qualified.clone(),
                    ));
                }
            }
            if let Some(u) = &comp.upgrade
                && let Some(ast::Member::Upgrade(us)) = members.get(u.member_index).copied()
            {
                todo.push((
                    BodyRef::Upgrade,
                    BodySyntax::Upgrade(us),
                    us.range(),
                    format!("{}.upgrade", comp.name),
                ));
            }
            for (which, syntax, range, qualified) in todo {
                let start = range.start;
                let body_text = &text[range.start as usize..range.end as usize];
                // A diagnostic may point at a setting above the body: its place
                // relative to the body is part of the key.
                let settings_at: Vec<i64> = comp
                    .settings
                    .iter()
                    .map(|s| i64::from(start) - i64::from(s.init_range.start))
                    .collect();
                let key = hash(&(mod_shape, ci, &qualified, body_text, settings_at));
                let cached = match self.checks.get(&key) {
                    Some(c) => {
                        stats.checks_reused += 1;
                        Arc::clone(c)
                    }
                    None => {
                        stats.checked += 1;
                        let mut checked = check_body(
                            CheckCx {
                                components: &components,
                                prelude: &prelude,
                                assets: &self.assets,
                                amounts: &amounts,
                            },
                            ci,
                            syntax,
                        );
                        // A wait stands on a line of its own [M2].
                        if let Some(r) = patina_ir::suspend::misplaced_site(&checked.body.stmts) {
                            checked.diagnostics.push(
                                Diagnostic::error(
                                    "P0811",
                                    r,
                                    "this waits in the middle of an expression",
                                )
                                .help("put the wait on a line of its own, or keep its value with `let x = …`"),
                            );
                        }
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
                    which,
                    cached.body.shifted(i64::from(start)),
                    comp.file.clone(),
                ));
            }
        }
        // In each file, in source order.
        diagnostics.sort_by(|a, b| {
            (a.file.as_str(), a.range.start).cmp(&(b.file.as_str(), b.range.start))
        });

        // Screens bind only real, synced state.
        for (path, text) in &self.screens {
            diagnostics.extend(screens::check(path, text, mod_id, &components));
        }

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
        let enum_names: Vec<Vec<String>> = prelude.enums.iter().map(|e| e.cases.clone()).collect();
        for (ci, which, body, file) in &bodies {
            let file_ix = parsed.iter().position(|(p, ..)| p == file).unwrap_or(0) as u32;
            let (_, text, _) = &parsed[file_ix as usize];
            let index = LineIndex::new(text);
            let at = index.line_col(body.range.start);
            let layout = frame::layout(&components[*ci]);
            let resumable = matches!(which, BodyRef::Fn(fi) if components[*ci].fns[*fi].waits);
            let key = hash(&(
                body,
                at.line,
                at.col,
                file_ix,
                &layout,
                resumable,
                &enum_names,
            ));
            let l = match self.lowers.get(&key) {
                Some(l) => {
                    stats.lowers_reused += 1;
                    Arc::clone(l)
                }
                None => {
                    stats.lowered += 1;
                    let l = Arc::new(lower_body(
                        body,
                        &layout,
                        &index,
                        file_ix,
                        resumable,
                        &enum_names,
                    ));
                    self.lowers.insert(key, Arc::clone(&l));
                    l
                }
            };
            lowered.push((*ci, *which, l));
        }

        let persist = |part: &str| versions.get(part).copied().unwrap_or(1);
        let input = LinkInput {
            mod_id,
            files,
            components: &components,
            bodies: lowered
                .iter()
                .map(|(c, h, l)| (*c, *h, l.as_ref()))
                .collect(),
            persist: &persist,
            uses: &self.uses,
            amounts: &amounts,
            prelude: &prelude,
        };
        match self.backend.link(&input) {
            Ok(linked) => {
                // What the save does to the running game [O5].
                let names = CheckCx {
                    components: &components,
                    prelude: &prelude,
                    assets: &self.assets,
                    amounts: &amounts,
                };
                let after = ReloadShape::of(&components, &names, &self.uses, &amounts);
                let before = self
                    .last
                    .clone()
                    .unwrap_or_else(|| ReloadShape::from_ledger(ledger_before));
                let mut warnings =
                    reload::check(&before, &after, &components, &names, &amount_ranges);
                warnings.sort_by(|a, b| {
                    (a.file.as_str(), a.range.start).cmp(&(b.file.as_str(), b.range.start))
                });
                diagnostics.extend(warnings);
                self.last = Some(after);
                Build {
                    diagnostics,
                    linked: Some(linked),
                    stats,
                    ledger,
                }
            }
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
