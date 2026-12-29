//! A mod's `pub` surface [X4, X6]: what a mod that depends on it is checked and built
//! against, and nothing else of it.
//!
//! The surface is declarations, written as Patina: every `pub` enum, every `pub`
//! struct's fields and which of the mod's own `pub` traits it offers, every `pub`
//! kind of data file (`pub data Chapter in "quests/"`, whose files a dependent writes
//! too [K5]), and every `pub` trait's functions and events, a function with a default
//! marked `@default` and its code left out: a default runs in the trait's own mod,
//! whoever offers the trait ([`marks::DEFAULT`]; stage 39).
//! And each `pub` unit's `pub` functions, as signatures without bodies, each
//! marked `@computes_only` when it and everything it calls changes nothing [H3]: what
//! a dependent's brain file may name as `Script("mod:name")`, checked there by its
//! shape and that verdict [H2, X4]; and `@waits` when it waits, so a dependent's call
//! knows it must wait with it [M3] ([`marks`]). Each `pub` per-handle unit, with the
//! `pub` traits it offers and its type's key (`@key(belts:conveyor)`), so other mods
//! can name it and ask a found unit whether it is one [X5].
//! A dependent reads this text as one more file whose types are in scope
//! ([`crate::prelude::declare_types_from`]); it never sees the dependency's trees,
//! bodies or private items. The text is made from the dependency's scripts
//! ([`Interface::of`]), or read from the section its component carries or the
//! `interface.pta` beside its manifest ([`Interface::from_section`]), which another
//! toolchain may write ([`header`], [`foreign`]). `docs/reference/interfaces.md` is
//! the format's specification.

pub mod foreign;
pub mod header;
pub mod marks;
mod uses;

pub use header::{Header, Producer};
pub use uses::{DepFn, contract_check, deprecated_uses, optional_uses, surface_fns};

use std::collections::BTreeSet;

use patina_syntax::{SyntaxNode, ast};

use crate::surface::{KindClass, SideRole, Words};

/// How the surface names a `pub` unit's `internal fn`, on a line of its own: a
/// comment, not a declaration, so a dependent can't call it, and a release that
/// makes a `pub fn` internal is graded breaking (the function is gone). A
/// dependent's checker reads it back ([`internal_fns`]) to say why a call of it is
/// refused (P0230).
pub const INTERNAL: &str = "// internal fn ";

/// How the surface marks a `sync(viewers)` var of any of the mod's units, `pub`
/// or not, on a line of its own after the declarations: `// viewers Auction.bids`.
/// Only the players the server opened a screen for have one, so a dependent's client
/// code opening a screen that shows it is refused (P0891) [A5; the owner's decision,
/// 2026-12-05]. A comment: it names a var, never declares one.
pub const VIEWERS: &str = "// viewers ";

/// The `sync(viewers)` vars a surface marks ([`VIEWERS`]), by unit and var name.
pub fn viewers_vars(text: &str) -> BTreeSet<(String, String)> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(VIEWERS))
        .filter_map(|rest| {
            let (c, v) = rest.trim().split_once('.')?;
            Some((c.to_string(), v.to_string()))
        })
        .collect()
}

/// The name of the `pub` unit whose head is `line` (`pub block Conveyor: Freezable
/// {`, maybe after its marks and `deprecated("…") `), at the start of a line of the
/// surface, for the kinds' words `words` (the profile's `kind_words(…)` of a class).
fn unit_head<'l>(line: &'l str, words: &[&str]) -> Option<&'l str> {
    let t = line.trim_end();
    if line.starts_with(char::is_whitespace) || !t.ends_with('{') {
        return None;
    }
    let at = words.iter().find_map(|w| {
        let head = format!("pub {w} ");
        t.find(&head).map(|at| at + head.len())
    })?;
    t[at..]
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .filter(|n| !n.is_empty())
}

/// The `internal fn`s a surface names ([`INTERNAL`]), by unit and function name,
/// inside the units of the kinds whose words are `words` (the profile's
/// `kind_words(KindClass::Attached)`).
pub fn internal_fns(text: &str, words: &[&str]) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    let mut unit: Option<&str> = None;
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            unit = unit_head(line, words);
            continue;
        }
        if let (Some(c), Some(name)) = (unit, line.trim().strip_prefix(INTERNAL)) {
            out.insert((c.to_string(), name.trim().to_string()));
        }
    }
    out
}

/// The `pub` surface of the mod `module`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Interface {
    /// The mod's id (`base`).
    pub module: String,
    /// Its `pub` declarations, as Patina source, its marks as version 4 writes them
    /// ([`marks`]).
    pub text: String,
    /// The namespace it keys what it declares in, when its `mod.toml` names one
    /// that is not its id (`base` for `base-items`) [K1].
    pub namespace: Option<String>,
    /// The tool that wrote it: Patina's compiler, or another toolchain's, whose
    /// surface may declare only what a foreign surface allows
    /// ([`foreign`]).
    pub producer: Producer,
    /// Why the dependency has no interface, when it ships none: a mod another
    /// toolchain built without writing one. The host says why, in its words (how
    /// to rebuild it); a use of the dependency's names is P0233 with that as its
    /// help, and the rest of the mod still checks.
    pub missing: Option<String>,
}

/// The custom section a built component carries its mod's surface in, so a dependent
/// builds against the component when the folder has no scripts [X6; crossmod-1 P].
pub const SECTION: &str = "patina:interface";

impl Interface {
    /// This surface as [`SECTION`] holds it, and as `interface.pta` beside a
    /// manifest does: its header line ([`Header::line`]), then the text.
    pub fn to_section(&self) -> Vec<u8> {
        format!("{}\n{}", self.header().line(&self.module), self.text).into_bytes()
    }

    /// The header this surface is written with: version 4, its producer, the
    /// edition and its namespace.
    pub fn header(&self) -> Header {
        Header {
            version: header::VERSION,
            producer: self.producer.clone(),
            edition: patina_syntax::EDITION.to_string(),
            namespace: self.namespace.clone(),
        }
    }

    /// The surface of `module` from what [`SECTION`] (or an `interface.pta`) holds;
    /// `None` for one this compiler can't read ([`Interface::read_section`] says
    /// why).
    pub fn from_section(module: &str, data: &[u8]) -> Option<Interface> {
        Self::read_section(module, data).ok()
    }

    /// The surface of `module` from what [`SECTION`] (or an `interface.pta`) holds,
    /// or why it can't be read: not UTF-8 text, or a header this compiler doesn't
    /// read ([`Header::read`]).
    pub fn read_section(module: &str, data: &[u8]) -> Result<Interface, String> {
        let text = std::str::from_utf8(data).map_err(|_| "the interface is not UTF-8 text")?;
        let (head, rest) = text.split_once('\n').unwrap_or((text, ""));
        let header = Header::read(head.trim_end_matches('\r'), module)?;
        Ok(Interface {
            module: module.to_string(),
            text: rest.to_string(),
            namespace: header.namespace,
            producer: header.producer,
            missing: None,
        })
    }

    /// The surface of a mod that declares nothing `pub` (a data pack, say).
    pub fn empty(module: &str) -> Interface {
        Interface {
            module: module.to_string(),
            ..Interface::default()
        }
    }

    /// The surface of a dependency that ships none: built by a toolchain that writes
    /// no interface. `why` is the host's help, in its words (how to rebuild it); a use
    /// of the dependency's names is P0233.
    pub fn missing(module: &str, why: &str) -> Interface {
        Interface {
            module: module.to_string(),
            missing: Some(why.to_string()),
            ..Interface::default()
        }
    }

    /// The path a dependent knows the surface by: where a default's code is, for
    /// its lines and the file's record in the debug section.
    pub fn path(&self) -> String {
        format!("deps/{}.pta", self.module)
    }

    /// Whether `path` is a dependency's surface ([`Interface::path`]), whose
    /// functions are signatures: their code stays with their mod.
    pub fn is_surface(path: &str) -> bool {
        path.starts_with("deps/")
    }

    /// The surface of `module`, from its scripts: each `(path, text, tree)`, in
    /// path order. Positions and private items leave no trace in it, so an edit
    /// that changes nothing `pub` gives the same surface. `computes` are the
    /// functions that compute only, by unit and function name, from the
    /// mod's check ([`crate::purity`]); a function not among them is taken to
    /// change things.
    pub fn of(
        module: &str,
        host: Words<'_>,
        files: &[(&str, &str, &SyntaxNode)],
        computes: &BTreeSet<(String, String)>,
        waits: &BTreeSet<(String, String)>,
    ) -> Interface {
        Self::of_marked(
            module,
            host,
            files,
            computes,
            waits,
            &std::collections::BTreeMap::new(),
        )
    }

    /// [`Interface::of`], with each function's surface marks, the host dialect's
    /// words (`@predicted`), written before its signature, by holder and function
    /// name [K3; base-lib-4].
    pub fn of_marked(
        module: &str,
        host: Words<'_>,
        files: &[(&str, &str, &SyntaxNode)],
        computes: &BTreeSet<(String, String)>,
        waits: &BTreeSet<(String, String)>,
        marks: &std::collections::BTreeMap<(String, String), Vec<String>>,
    ) -> Interface {
        let mut text = String::new();
        // The mod's own traits that aren't `pub`: a dependent can't name them, so a
        // unit's or a struct's offer of one stays off its surface.
        let private_traits: BTreeSet<String> = files
            .iter()
            .filter_map(|(_, _, tree)| ast::SourceFile::cast(tree))
            .flat_map(|sf| sf.traits().filter(|t| !t.is_pub()).collect::<Vec<_>>())
            .filter_map(|t| t.name().map(|n| n.text.clone()))
            .collect();
        for (_, src, tree) in files {
            let Some(sf) = ast::SourceFile::cast(tree) else {
                continue;
            };
            // Each `pub` item with where it starts, to keep them in source order.
            let mut items: Vec<(u32, String)> = Vec::new();
            let slice = |n: &SyntaxNode| src[n.range.start as usize..n.range.end as usize].trim();
            // A `pub` kind of data file: a dependent writes files of it in its own
            // `data/` folder, checked against the structs it names [Q2; K5].
            for d in host.items(sf, KindClass::Records).filter(|d| d.is_pub()) {
                items.push((d.range().start, slice(d.syntax()).to_string()));
            }
            for e in sf.enums().filter(|e| e.is_pub()) {
                items.push((e.range().start, slice(e.syntax()).to_string()));
            }
            // A `pub` type alias: a dependent names the combination too [F12].
            for a in sf.type_aliases().filter(|a| a.is_pub()) {
                items.push((a.syntax().range.start, slice(a.syntax()).to_string()));
            }
            // A `pub` amount type: a dependent names it, mints it where the owner
            // grants that, and passes it to the owner's functions [X4; rung 13].
            for a in host.items(sf, KindClass::Conserved).filter(|a| a.is_pub()) {
                items.push((a.syntax().range.start, slice(a.syntax()).to_string()));
            }
            for t in sf.traits().filter(|t| t.is_pub()) {
                items.push((t.range().start, trait_surface(src, t)));
            }
            for s in sf.structs().filter(|s| s.is_pub()) {
                let Some(name) = s.name() else { continue };
                // Its fields, with their defaults, and the traits it offers but the
                // mod's private ones: a dependent's data names it where one of its
                // `pub` traits is wanted [Q2; K5], and a game starts a dependency's
                // motion itself, a struct offering the host's `Motion` (K1c; the
                // owner's decisions, 2026-12-04). Its functions are code, which
                // stays with its mod.
                let offers: Vec<String> = s
                    .traits_qualified()
                    .into_iter()
                    .filter(|(q, t)| q.is_some() || !private_traits.contains(&t.text))
                    .map(|(q, t)| match q {
                        Some(q) => format!("{}.{}", q.text, t.text),
                        None => t.text.clone(),
                    })
                    .collect();
                let offers = if offers.is_empty() {
                    String::new()
                } else {
                    format!(": {}", offers.join(", "))
                };
                // Its modifiers, as written: a unique struct is one on the surface too,
                // so a dependent hands it over and never copies it [A6; stage 39].
                let modifiers: String = s
                    .modifiers()
                    .filter_map(|m| m.word())
                    .map(|w| format!("{} ", w.text))
                    .collect();
                let mut item = format!(
                    "{}pub {modifiers}struct {}{offers} {{\n",
                    deprecated(s.syntax()),
                    name.text
                );
                for f in s.fields() {
                    item.push_str("    ");
                    item.push_str(slice(f.syntax()));
                    item.push('\n');
                }
                item.push('}');
                items.push((s.range().start, item));
            }
            // A `pub` unit, with its `pub` events and its `pub` functions as
            // signatures: what a dependent names, hears and calls, and what its
            // brain file may name [H2, X4]. Their code stays with the mod. A `pub`
            // unit with neither is still on the surface: a dependent names it
            // (`with Hinge`) [K2e, K2b; base-lib-1].
            for c in host.items(sf, KindClass::Attached) {
                let is_pub = c.is_pub();
                let local = host.side(c.modifiers(), SideRole::Local).is_some();
                let Some(name) = c.name().filter(|_| is_pub && !local) else {
                    continue;
                };
                let word = c.word().map_or("", |w| w.text.as_str());
                let mut fns = String::new();
                for m in c.members() {
                    // A setting, as it is written: a unit's settings are its data
                    // face, which other mods' data sets and a gizmo for it ties handles
                    // to [E5; ladder-on-base C2]. Game code in a dependent doesn't read
                    // them: its calls reach functions and `pub var`s only.
                    if let ast::Member::Setting(st) = m {
                        let one_line = slice(st.syntax())
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        fns.push_str(&format!("    {one_line}\n"));
                        continue;
                    }
                    // A `pub var`, as it is written: a dependent reads it through the
                    // function its mod makes for it, and its type is read as the
                    // mod's own build reads it [K2b; the owner, 2026-11-20].
                    if let ast::Member::Var(v) = m
                        && v.is_pub()
                    {
                        let text = slice(v.syntax());
                        let text = match v.syntax().node(patina_syntax::SyntaxKind::WasClause) {
                            Some(w) => {
                                src[v.syntax().range.start as usize..w.range.start as usize].trim()
                            }
                            None => text,
                        };
                        let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        fns.push_str(&format!("    {one_line}\n"));
                        continue;
                    }
                    if let ast::Member::Event(e) = m
                        && e.is_pub()
                    {
                        let one_line = slice(e.syntax())
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ");
                        fns.push_str(&format!("    {one_line}\n"));
                        continue;
                    }
                    let ast::Member::Fn(f) = m else { continue };
                    // An `internal fn`: named in a comment, never declared.
                    if f.is_internal()
                        && let Some(n) = f.name()
                    {
                        fns.push_str(&format!("    {INTERNAL}{}\n", n.text));
                        continue;
                    }
                    let Some(fname) = f.name().filter(|_| f.is_pub()) else {
                        continue;
                    };
                    let one_line = |n: &SyntaxNode| -> String {
                        slice(n).split_whitespace().collect::<Vec<_>>().join(" ")
                    };
                    // Its marks before it: the core's, then the host's (`{MARKS:…}`,
                    // filled once the host's are known).
                    let key = (name.text.clone(), fname.text.clone());
                    let mut core = String::new();
                    if computes.contains(&key) {
                        core.push_str(&format!("@{} ", marks::COMPUTES_ONLY));
                    }
                    if waits.contains(&key) {
                        core.push_str(&format!("@{} ", marks::WAITS));
                    }
                    let params: Vec<String> = f.params().map(|p| one_line(p.syntax())).collect();
                    fns.push_str(&format!(
                        "    {core}{{MARKS:{}:{}}}{}pub fn {}({})",
                        name.text,
                        fname.text,
                        deprecated(f.syntax()),
                        fname.text,
                        params.join(", ")
                    ));
                    if let Some(r) = f.ret() {
                        fns.push_str(&format!(" -> {}", one_line(r.syntax())));
                    }
                    if let Some(r) = f.fails() {
                        fns.push_str(&format!(" fails {}", one_line(r.syntax())));
                    }
                    fns.push('\n');
                }
                // The `pub` traits it offers: a dependent hears their events on it
                // through `needs` (`on belt.thawed`) [X3].
                let traits: Vec<&str> = c
                    .traits()
                    .into_iter()
                    .map(|t| t.text.as_str())
                    .filter(|t| !private_traits.contains(*t))
                    .collect();
                let offers = if traits.is_empty() {
                    String::new()
                } else {
                    format!(": {}", traits.join(", "))
                };
                items.push((
                    c.range().start,
                    format!(
                        "{}pub {word} {}{offers} {{\n{fns}}}",
                        deprecated(c.syntax()),
                        name.text
                    ),
                ));
            }
            // A `pub block`, with the `pub` traits it offers: other mods name it
            // [X5]. Its code, and its definition, stay with its mod; its type's key
            // is named in it once the mod's definitions are known
            // ([`Interface::with_handle_keys`]).
            for b in host.items(sf, KindClass::PerHandle).filter(|b| b.is_pub()) {
                let Some(name) = b.name() else { continue };
                let word = b.word().map_or("", |w| w.text.as_str());
                let traits: Vec<&str> = b
                    .traits()
                    .into_iter()
                    .map(|t| t.text.as_str())
                    .filter(|t| !private_traits.contains(*t))
                    .collect();
                let offers = if traits.is_empty() {
                    String::new()
                } else {
                    format!(": {}", traits.join(", "))
                };
                items.push((
                    b.range().start,
                    format!(
                        "{}pub {word} {}{offers} {{\n}}",
                        deprecated(b.syntax()),
                        name.text
                    ),
                ));
            }
            // An `extend` block's `pub` functions, as signatures: a dependent calls
            // them on its own values, and they run as their mod (base's motion
            // shortcuts, `entity.motion.pull(…)`) [K2c; base-lib-4, Q8].
            for e in sf.extends() {
                let path: Vec<&str> = e.path().iter().map(|t| t.text.as_str()).collect();
                if path.is_empty() {
                    continue;
                }
                let one_line = |n: &SyntaxNode| -> String {
                    slice(n).split_whitespace().collect::<Vec<_>>().join(" ")
                };
                let mut fns = String::new();
                for m in e.members() {
                    let ast::Member::Fn(f) = m else { continue };
                    let Some(fname) = f.name().filter(|_| f.is_pub()) else {
                        continue;
                    };
                    let params: Vec<String> = f.params().map(|p| one_line(p.syntax())).collect();
                    let holder = path.last().copied().unwrap_or_default();
                    fns.push_str(&format!(
                        "    {{MARKS:{holder}:{}}}pub fn {}({})",
                        fname.text,
                        fname.text,
                        params.join(", ")
                    ));
                    if let Some(r) = f.ret() {
                        fns.push_str(&format!(" -> {}", one_line(r.syntax())));
                    }
                    if let Some(r) = f.fails() {
                        fns.push_str(&format!(" fails {}", one_line(r.syntax())));
                    }
                    fns.push('\n');
                }
                if !fns.is_empty() {
                    items.push((
                        e.range().start,
                        format!("extend {} {{\n{fns}}}", path.join(".")),
                    ));
                }
            }
            items.sort_by_key(|(at, _)| *at);
            for (_, item) in items {
                text.push_str(&item);
                text.push_str("\n\n");
            }
        }
        // Each unit's `sync(viewers)` vars, `pub` or not: a dependent's client
        // code opens no screen that shows one [A5].
        let mut viewers: Vec<String> = Vec::new();
        for (_, _, tree) in files {
            let Some(sf) = ast::SourceFile::cast(tree) else {
                continue;
            };
            let attached = host.items(sf, KindClass::Attached);
            for c in attached.filter(|c| host.side(c.modifiers(), SideRole::Local).is_none()) {
                let Some(name) = c.name() else { continue };
                for m in c.members() {
                    if let ast::Member::Var(v) = m
                        && host
                            .replicate(v.modifiers())
                            .and_then(|s| s.audience)
                            .as_deref()
                            == Some("viewers")
                        && let Some(vn) = v.name()
                    {
                        viewers.push(format!("{VIEWERS}{}.{}\n", name.text, vn.text));
                    }
                }
            }
        }
        viewers.sort();
        viewers.dedup();
        for line in viewers {
            text.push_str(&line);
        }
        Interface {
            module: module.to_string(),
            text: fill_marks(&text, marks),
            ..Interface::default()
        }
    }

    /// This surface, of a mod that keys what it declares in `namespace` (its
    /// `mod.toml`'s), when that is not its id [K1].
    pub fn in_namespace(mut self, namespace: Option<&str>) -> Interface {
        self.namespace = namespace
            .filter(|ns| *ns != self.module)
            .map(str::to_string);
        self
    }

    /// This surface with each `pub` per-handle unit's type key marked before it
    /// (`@key(belts:conveyor) pub block Conveyor { }`, [`marks::KEY`]), for the
    /// per-handle kinds' words `words`: `key_of` gives a unit's, by its name, from the
    /// host's data ([`crate::dialect::Dialect::handle_key`]); a unit it gives none for
    /// names none [X5].
    pub fn with_handle_keys(
        mut self,
        words: &[&str],
        key_of: impl Fn(&str) -> Option<String>,
    ) -> Interface {
        let mut out = String::with_capacity(self.text.len());
        for line in self.text.split_inclusive('\n') {
            if let Some(k) = unit_head(line, words).and_then(&key_of) {
                out.push_str(&format!("@{}({k}) ", marks::KEY));
            }
            out.push_str(line);
        }
        self.text = out;
        self
    }
}

/// The surface's places for functions' host marks (`{MARKS:<holder>:<fn>}`), each
/// filled with its function's marks (`@<word> ` each), or removed.
fn fill_marks(
    text: &str,
    marks: &std::collections::BTreeMap<(String, String), Vec<String>>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{MARKS:") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + "{MARKS:".len()..];
        let Some(end) = tail.find('}') else {
            rest = tail;
            break;
        };
        let (holder, fname) = tail[..end].split_once(':').unwrap_or(("", ""));
        for mark in marks
            .get(&(holder.to_string(), fname.to_string()))
            .into_iter()
            .flatten()
        {
            out.push('@');
            out.push_str(mark);
            out.push(' ');
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The text of file `path` with each dependency's type, trait and unit it names bare, by
/// the mod it is from or by an import's name, named by its mod (`beltworks.Speed`): what
/// its interface is written from. None when it names none [X6].
pub fn named_by_mod(
    prelude: &crate::prelude::HostPrelude,
    path: &str,
    src: &str,
    tree: &SyntaxNode,
) -> Option<String> {
    use patina_syntax::SyntaxKind as K;
    fn walk(n: &SyntaxNode, named: &mut Vec<patina_syntax::TextRange>) {
        match n.kind {
            K::TypeRef | K::NameRef => named.extend(n.token_kind(K::Ident).map(|t| t.range)),
            K::WithClause => named.extend(
                (n.nodes().filter(|x| x.kind == K::Name))
                    .filter_map(|x| x.token_kind(K::Ident))
                    .map(|t| t.range),
            ),
            _ => {}
        }
        for c in n.nodes() {
            walk(c, named);
        }
    }
    let mut named = Vec::new();
    walk(tree, &mut named);
    let sf = ast::SourceFile::cast(tree)?;
    for s in sf.structs() {
        named.extend(s.traits_qualified().iter().map(|(_, t)| t.range));
    }
    named.sort_by_key(|r| r.start);
    let (mut out, mut at) = (String::new(), 0);
    for r in named {
        let (from, to) = (r.start as usize, r.end as usize);
        if src[..from].trim_end().ends_with('.') {
            continue;
        }
        if let Some(full) = prelude.by_its_mod(path, &src[from..to]) {
            out.push_str(&src[at..from]);
            out.push_str(&full);
            at = to;
        }
    }
    (at > 0).then(|| out + &src[at..])
}

/// A `pub` trait as its surface writes it: as written, but each function with a
/// default marked `@default` and its code left out, since the default runs in the
/// trait's own mod and a dependent only needs to know that it may leave it out
/// ([`marks::DEFAULT`]).
fn trait_surface(src: &str, t: ast::TraitItem<'_>) -> String {
    let range = t.syntax().range;
    let (start, end) = (range.start as usize, range.end as usize);
    // Each default's edit, as a range of the trait's text and what replaces it.
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for f in t.fns() {
        // Where its code starts (its block, or its `=>`) and ends.
        let code = match (f.body(), f.arrow_value()) {
            (Some(b), _) => Some((
                b.syntax().range.start as usize,
                b.syntax().range.end as usize,
            )),
            (None, Some(e)) => f
                .syntax()
                .tokens()
                .find(|tok| tok.text == "=>")
                .map(|tok| (tok.range.start as usize, e.range().end as usize)),
            (None, None) => None,
        };
        let (Some((code, code_end)), Some(fn_word)) =
            (code, f.syntax().tokens().find(|tok| tok.text == "fn"))
        else {
            continue;
        };
        let fn_at = fn_word.range.start as usize;
        let sig = src[fn_at..code].trim_end();
        edits.push((fn_at, code_end, format!("@{} {sig}", marks::DEFAULT)));
    }
    let mut out = String::new();
    let mut at = start;
    for (from, to, with) in edits {
        out.push_str(&src[at..from]);
        out.push_str(&with);
        at = to;
    }
    out.push_str(&src[at..end]);
    out.trim().to_string()
}

/// `deprecated("why") ` as an item or member writes it, for a surface that writes
/// the rest again; empty when it isn't [X6; crossmod-1 I].
fn deprecated(node: &SyntaxNode) -> String {
    if ast::deprecation(node).is_none() {
        return String::new();
    }
    let why = node
        .tokens()
        .take_while(|t| t.text != ")")
        .find(|t| t.kind == patina_syntax::SyntaxKind::Str)
        .map_or("", |t| t.text.as_str());
    format!("deprecated({why}) ")
}
