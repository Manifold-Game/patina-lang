//! A mod's `pub` surface [X4, X6]: what a mod that depends on it is checked and built
//! against, and nothing else of it.
//!
//! The surface is declarations, written as Patina: every `pub` enum, every `pub`
//! struct's fields and which of the mod's own `pub` traits it offers, every `pub`
//! kind of data file (`pub data Chapter in "quests/"`, whose files a dependent writes
//! too [K5]), and every `pub` trait whole, a default's code included (a
//! default is compiled into each offerer, so it is part of what the trait says).
//! And each `pub` component's `pub` functions, as signatures without bodies, each
//! marked `// computes only` when it and everything it calls changes nothing
//! [H3]: what a dependent's brain file may name as `Script("mod:name")`, checked
//! there by its shape and that verdict [H2, X4]; and `// waits` when it waits, so a
//! dependent's call knows it must wait with it [M3]. Each `pub block`, with the `pub`
//! traits it offers and its type's key (`// key belts:conveyor`), so other mods can
//! name it and ask a block whether it is one [X5].
//! A dependent reads this text as one more file whose types are in scope
//! ([`crate::prelude::declare_types_from`]); it never sees the dependency's trees,
//! bodies or private items. Today the text is made from the dependency's scripts
//! ([`Interface::of`]); a built package can carry the same text later, and a
//! dependent built against a mod it has no source for reads it from there.

use std::collections::BTreeSet;

use patina_syntax::{SyntaxNode, SyntaxToken, ast};

use crate::prelude::HostPrelude;
use crate::surface::{KindClass, SideRole, Words};
use crate::ty::Ty;

/// How the surface marks a function that computes only [H3].
pub const COMPUTES_ONLY: &str = "// computes only";

/// How the surface marks a function that waits, which a dependent's call must wait
/// for with it [M3, X4].
pub const WAITS: &str = "// waits";

/// How the surface names a `pub` component's `internal fn`, on a line of its own: a
/// comment, not a declaration, so a dependent can't call it, and a release that
/// makes a `pub fn` internal is graded breaking (the function is gone). A
/// dependent's checker reads it back ([`internal_fns`]) to say why a call of it is
/// refused (P0230).
pub const INTERNAL: &str = "// internal fn ";

/// How the surface names a `pub block`'s type key, on a line of its own inside it:
/// the key the engine declares the type's offers under, which a dependent asks a
/// found block by (`thing.block?.Conveyor`) [X5]. A comment, not a declaration; a
/// release that changes it is graded breaking ([`crate::grade`]).
pub const BLOCK_KEY: &str = "// key ";

/// How the surface marks a `sync(viewers)` var of any of the mod's components, `pub`
/// or not, on a line of its own after the declarations: `// viewers Auction.bids`.
/// Only the players the server opened a screen for have one, so a dependent's client
/// code opening a screen that shows it is refused (P0891) [A5; the owner's decision,
/// 2026-12-05]. A comment: it names a var, never declares one.
pub const VIEWERS: &str = "// viewers ";

/// The `sync(viewers)` vars a surface marks ([`VIEWERS`]), by component and var name.
pub fn viewers_vars(text: &str) -> BTreeSet<(String, String)> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix(VIEWERS))
        .filter_map(|rest| {
            let (c, v) = rest.trim().split_once('.')?;
            Some((c.to_string(), v.to_string()))
        })
        .collect()
}

/// The name of the `pub block` whose head is `line` (`pub block Conveyor: Freezable {`,
/// maybe after `deprecated("…") `), at the start of a line of the surface.
// bridge(stage 4): reads the surface text in Manifold's words; stage 4 reads
// the generated surface through the host's profile.
fn block_head(line: &str) -> Option<&str> {
    let t = line.trim_end();
    if line.starts_with(char::is_whitespace) || !t.ends_with('{') {
        return None;
    }
    let at = t.find("pub block ")? + "pub block ".len();
    t[at..]
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()
        .filter(|n| !n.is_empty())
}

/// The type key the surface names for its `pub block` `name` ([`BLOCK_KEY`]); `None`
/// when it names none (a surface written before blocks' keys were).
pub fn block_key(text: &str, name: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            inside = block_head(line) == Some(name);
            continue;
        }
        if inside && let Some(k) = line.trim().strip_prefix(BLOCK_KEY) {
            return Some(k.trim().to_string());
        }
    }
    None
}

/// The `internal fn`s a surface names, by component and function name.
// bridge(stage 4): reads the surface text in Manifold's words; stage 4 reads
// the generated surface through the host's profile.
pub fn internal_fns(text: &str) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    let mut component: Option<String> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("pub component ") {
            component = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .map(str::to_string);
            continue;
        }
        if let (Some(c), Some(name)) = (&component, t.strip_prefix(INTERNAL)) {
            out.insert((c.clone(), name.trim().to_string()));
        }
    }
    out
}

/// The functions of `text` (a surface) whose line carries `mark`, by component and
/// function name: how a dependent reads [`WAITS`] and [`COMPUTES_ONLY`] back.
// bridge(stage 4): reads the surface text in Manifold's words; stage 4 reads
// the generated surface through the host's profile.
pub fn marked(text: &str, mark: &str) -> BTreeSet<(String, String)> {
    let mut out = BTreeSet::new();
    let mut component: Option<String> = None;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("pub component ") {
            component = rest
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .next()
                .map(str::to_string);
            continue;
        }
        if t == "}" {
            component = None;
            continue;
        }
        if let (Some(c), Some(rest)) = (&component, t.strip_prefix("pub fn "))
            && t.contains(mark)
            && let Some(name) = rest.split('(').next()
        {
            out.insert((c.clone(), name.trim().to_string()));
        }
    }
    out
}

/// The `pub` surface of the mod `module`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Interface {
    /// The mod's id (`base`).
    pub module: String,
    /// Its `pub` declarations, as Patina source.
    pub text: String,
    /// The namespace it keys what it declares in, when its `mod.toml` names one
    /// that is not its id (`base` for `base-items`) [K1].
    pub namespace: Option<String>,
}

/// The custom section a built component carries its mod's surface in, so a dependent
/// builds against the component when the folder has no scripts [X6; crossmod-1 P].
pub const SECTION: &str = "patina:interface";

/// The first line of [`SECTION`]'s text, then the namespace (`-` for none).
const SECTION_HEADER: &str = "patina-interface 1";

impl Interface {
    /// This surface as [`SECTION`] holds it: a header with its namespace, then the
    /// text.
    pub fn to_section(&self) -> Vec<u8> {
        format!(
            "{SECTION_HEADER} {}\n{}",
            self.namespace.as_deref().unwrap_or("-"),
            self.text
        )
        .into_bytes()
    }

    /// The surface of `module` from what [`SECTION`] holds; `None` for a section of
    /// another version.
    pub fn from_section(module: &str, data: &[u8]) -> Option<Interface> {
        let text = std::str::from_utf8(data).ok()?;
        let (head, rest) = text.split_once('\n')?;
        let namespace = head.strip_prefix(SECTION_HEADER)?.trim();
        Some(Interface {
            module: module.to_string(),
            text: rest.to_string(),
            namespace: (namespace != "-").then(|| namespace.to_string()),
        })
    }

    /// The surface of a mod that declares nothing `pub` (a data pack, say).
    pub fn empty(module: &str) -> Interface {
        Interface {
            module: module.to_string(),
            text: String::new(),
            namespace: None,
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
    /// functions that compute only, by component and function name, from the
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

    /// [`Interface::of`], with each function predicted code in another mod may call
    /// marked after its signature (`// predicted`), by holder and function name
    /// [K3; base-lib-4].
    pub fn of_marked(
        module: &str,
        host: Words<'_>,
        files: &[(&str, &str, &SyntaxNode)],
        computes: &BTreeSet<(String, String)>,
        waits: &BTreeSet<(String, String)>,
        predictable: &std::collections::BTreeMap<(String, String), crate::items::Predictable>,
    ) -> Interface {
        let mut text = String::new();
        // The mod's own traits that aren't `pub`: a dependent can't name them, so a
        // component's or a struct's offer of one stays off its surface.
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
                items.push((t.range().start, slice(t.syntax()).to_string()));
            }
            for s in sf.structs().filter(|s| s.is_pub()) {
                let Some(name) = s.name() else { continue };
                // Its fields, with their defaults, and the traits it offers but the
                // mod's private ones: a dependent's data names it where one of its
                // `pub` traits is wanted [Q2; K5], and a game starts a dependency's
                // motion itself, a struct offering the host's `Motion` (K1c; the
                // owner's decisions, 2026-12-04). Its functions are code, which
                // stays with its mod.
                let offers: Vec<&str> = s
                    .traits()
                    .into_iter()
                    .map(|t| t.text.as_str())
                    .filter(|t| !private_traits.contains(*t))
                    .collect();
                let offers = if offers.is_empty() {
                    String::new()
                } else {
                    format!(": {}", offers.join(", "))
                };
                let mut item = format!(
                    "{}pub struct {}{offers} {{\n",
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
            // A `pub` component, with its `pub` events and its `pub` functions as
            // signatures: what a dependent names, hears and calls, and what its
            // brain file may name [H2, X4]. Their code stays with the mod. A `pub`
            // component with neither is still on the surface: a dependent names it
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
                    // A setting, as it is written: a component's settings are its data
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
                    let params: Vec<String> = f.params().map(|p| one_line(p.syntax())).collect();
                    fns.push_str(&format!(
                        "    {}pub fn {}({})",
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
                    if computes.contains(&(name.text.clone(), fname.text.clone())) {
                        fns.push(' ');
                        fns.push_str(COMPUTES_ONLY);
                    }
                    if waits.contains(&(name.text.clone(), fname.text.clone())) {
                        fns.push(' ');
                        fns.push_str(WAITS);
                    }
                    fns.push_str(&format!("{{PREDICTABLE:{}:{}}}", name.text, fname.text));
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
            // ([`Interface::with_block_keys`]).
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
                    fns.push_str(&format!("    pub fn {}({})", fname.text, params.join(", ")));
                    if let Some(r) = f.ret() {
                        fns.push_str(&format!(" -> {}", one_line(r.syntax())));
                    }
                    if let Some(r) = f.fails() {
                        fns.push_str(&format!(" fails {}", one_line(r.syntax())));
                    }
                    let holder = path.last().copied().unwrap_or_default();
                    fns.push_str(&format!("{{PREDICTABLE:{holder}:{}}}", fname.text));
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
        // Each component's `sync(viewers)` vars, `pub` or not: a dependent's client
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
                        && host.sync(v.modifiers()).and_then(|s| s.audience).as_deref()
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
            text: fill_marks(&text, predictable),
            namespace: None,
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

    /// This surface with each `pub block`'s type key named inside it ([`BLOCK_KEY`]):
    /// `key_of` gives a block's, by its name, from the mod's block definitions; a
    /// block it gives none for (no definition: its mod's build refused it, P0453)
    /// names none [X5].
    pub fn with_block_keys(mut self, key_of: impl Fn(&str) -> Option<String>) -> Interface {
        let mut out = String::with_capacity(self.text.len());
        for line in self.text.split_inclusive('\n') {
            out.push_str(line);
            if let Some(k) = block_head(line).and_then(&key_of) {
                out.push_str(&format!("    {BLOCK_KEY}{k}\n"));
            }
        }
        self.text = out;
        self
    }
}

/// The surface's places for predictable marks (`{PREDICTABLE:<holder>:<fn>}`), each
/// filled with its function's mark, or removed.
fn fill_marks(
    text: &str,
    marks: &std::collections::BTreeMap<(String, String), crate::items::Predictable>,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{PREDICTABLE:") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + "{PREDICTABLE:".len()..];
        let Some(end) = tail.find('}') else {
            rest = tail;
            break;
        };
        let (holder, fname) = tail[..end].split_once(':').unwrap_or(("", ""));
        if let Some(mark) = marks
            .get(&(holder.to_string(), fname.to_string()))
            .and_then(|p| p.mark())
        {
            out.push(' ');
            out.push_str(mark);
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// What a dependency's surface says of predicted code calling `holder`'s function
/// `fname` (`pub component Holder { … }` or `extend Holder { … }`) [K3; base-lib-4].
// bridge(stage 4): reads the surface text in Manifold's words; stage 4 reads
// the generated surface through the host's profile.
pub fn predictable_mark(text: &str, holder: &str, fname: &str) -> crate::items::Predictable {
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim();
        if t == format!("pub component {holder} {{")
            || t == format!("extend {holder} {{")
            || (t.starts_with("extend ") && t.ends_with(&format!(".{holder} {{")))
        {
            inside = true;
            continue;
        }
        if t == "}" {
            inside = false;
            continue;
        }
        if inside && t.starts_with(&format!("pub fn {fname}(")) {
            return crate::items::Predictable::of_line(t);
        }
    }
    crate::items::Predictable::No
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

/// What a contract mod (`kind = "contract"` in `mod.toml`) may hold: traits, enums and
/// structs, the vocabulary two mods agree on, and no code. A component of any kind,
/// an `extend`, an amount, a data kind, a host item or a struct's function is an error
/// (P0448) [X2; crossmod-1]. A trait's default stays: it is compiled into each
/// offerer.
pub fn contract_check(tree: &SyntaxNode, host: Words<'_>) -> Vec<crate::Diagnostic> {
    use patina_syntax::SyntaxKind as K;
    let mut out = Vec::new();
    let refuse = |at: patina_syntax::TextRange, what: &str| {
        crate::Diagnostic::error(
            "P0448",
            at,
            format!("a contract mod holds only traits, enums and structs, not {what}"),
        )
        .help("a contract is what mods agree on; the code that offers or uses it goes in a mod of its own")
    };
    for item in tree.nodes() {
        // A declaration of the host's, by its word: `a component`, `a data kind`.
        let declared = ast::KindItem::cast(item).map(|k| {
            let word = k.word().map_or("", |w| w.text.as_str());
            let article = if word.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            match host.class_of(k) {
                Some(KindClass::Records) => format!("{article} {word} kind"),
                _ => format!("{article} {word}"),
            }
        });
        let what = match item.kind {
            K::TraitItem | K::EnumItem | K::Error => continue,
            K::StructItem => {
                if let Some(f) = item.nodes().find(|n| n.kind == K::FnMember) {
                    let at = f
                        .nodes()
                        .find(|n| n.kind == K::Name)
                        .map_or(f.range, |n| n.range);
                    out.push(refuse(at, "a struct's function, which is code"));
                }
                continue;
            }
            K::KindItem => declared.as_deref().unwrap_or("a declaration"),
            K::ExtendItem => "an `extend`",
            K::HostItem => "a host item",
            _ => continue,
        };
        let at = item
            .nodes()
            .find(|n| n.kind == K::Name)
            .map_or(item.range, |n| n.range);
        out.push(refuse(at, what));
    }
    out
}

/// P0449 where a mod's own files name a type or component its dependency marks
/// `deprecated("…")` [X6; crossmod-1 I]. A name the mod declares itself is its own.
/// (A deprecated function or event is warned where it is called or heard.)
pub fn deprecated_uses(
    prelude: &crate::prelude::HostPrelude,
    components: &[crate::items::UnitSig],
    files: &[(&str, &SyntaxNode)],
) -> Vec<(String, crate::Diagnostic)> {
    let mut out = Vec::new();
    if prelude.deprecated.keys().all(|k| k.contains('.')) {
        return out;
    }
    fn names<'a>(node: &'a SyntaxNode, inside: bool, f: &mut dyn FnMut(&'a SyntaxToken, bool)) {
        let inside = inside || node.kind == patina_syntax::SyntaxKind::Name;
        for child in &node.children {
            match child {
                patina_syntax::SyntaxElement::Node(n) => names(n, inside, f),
                patina_syntax::SyntaxElement::Token(t)
                    if t.kind == patina_syntax::SyntaxKind::Ident =>
                {
                    f(t, inside)
                }
                patina_syntax::SyntaxElement::Token(_) => {}
            }
        }
    }
    let mut own = BTreeSet::new();
    for (_, tree) in files {
        names(tree, false, &mut |t, declared| {
            if declared {
                own.insert(t.text.clone());
            }
        });
    }
    let module_of = |name: &str| -> Option<String> {
        prelude.origins.get(name).cloned().or_else(|| {
            components
                .iter()
                .find(|c| c.is_attached() && c.name == name)
                .and_then(|c| c.foreign.clone())
        })
    };
    for (file, tree) in files {
        names(tree, false, &mut |t, declared| {
            if declared || own.contains(&t.text) {
                return;
            }
            if let Some(why) = prelude.deprecated.get(&t.text)
                && let Some(module) = module_of(&t.text)
            {
                out.push((
                    file.to_string(),
                    crate::check::deprecated_use(t.range, &t.text, &module, why),
                ));
            }
        });
    }
    out
}

/// P0621 where a mod's own files name a type or component of an optional dependency
/// outside an `if mod` block for it [X5; crossmod-1 O]: when the mod isn't loaded the
/// name is nothing. A component's `needs` of one is outside every block. A name the
/// mod declares itself is its own.
pub fn optional_uses(
    prelude: &crate::prelude::HostPrelude,
    components: &[crate::items::UnitSig],
    files: &[(&str, &SyntaxNode)],
) -> Vec<(String, crate::Diagnostic)> {
    let mut out = Vec::new();
    if prelude.optional.is_empty() {
        return out;
    }
    let same = |a: &str, b: &str| a == b || a.replace('-', "_") == b.replace('-', "_");
    // Whose optional dependency's a name is.
    let module_of = |name: &str| -> Option<String> {
        prelude
            .origins
            .get(name)
            .cloned()
            .or_else(|| {
                components
                    .iter()
                    .find(|c| (c.is_attached() || c.is(KindClass::PerHandle)) && c.name == name)
                    .and_then(|c| c.foreign.clone())
            })
            .filter(|m| prelude.optional.contains(m))
    };
    fn walk<'a>(
        node: &'a SyntaxNode,
        inside: bool,
        scope: &mut Vec<String>,
        f: &mut dyn FnMut(&'a SyntaxToken, bool, &[String]),
    ) {
        use patina_syntax::{SyntaxElement as E, SyntaxKind as K};
        // A name declares, except one a `with` lists: that names a component
        // (`Player with Purse`).
        let inside = inside || node.kind == K::Name;
        // `if mod x { … }`: its block, and nothing after it, is x's.
        let opened = (node.kind == K::IfStmt)
            .then(|| ast::IfStmt::cast(node).and_then(|i| i.if_mod()))
            .flatten()
            .map(|t| t.text.clone());
        let mut block_seen = false;
        for child in &node.children {
            match child {
                E::Node(n) => {
                    let opens = opened.is_some() && n.kind == K::Block && !block_seen;
                    if n.kind == K::Block {
                        block_seen = true;
                    }
                    if opens {
                        scope.push(opened.clone().unwrap_or_default());
                    }
                    if node.kind == K::WithClause && n.kind == K::Name {
                        for c in &n.children {
                            match c {
                                E::Token(t) if t.kind == K::Ident => f(t, inside, scope),
                                E::Node(m) => walk(m, inside, scope, f),
                                E::Token(_) => {}
                            }
                        }
                        continue;
                    }
                    walk(n, inside, scope, f);
                    if opens {
                        scope.pop();
                    }
                }
                E::Token(t) if t.kind == K::Ident && node.kind != K::IfMod => f(t, inside, scope),
                E::Token(_) => {}
            }
        }
    }
    let mut own = BTreeSet::new();
    for (_, tree) in files {
        walk(tree, false, &mut Vec::new(), &mut |t, declared, _| {
            if declared {
                own.insert(t.text.clone());
            }
        });
    }
    for (file, tree) in files {
        walk(tree, false, &mut Vec::new(), &mut |t, declared, scope| {
            if declared || own.contains(&t.text) {
                return;
            }
            let Some(module) = module_of(&t.text) else {
                return;
            };
            if scope.iter().any(|s| same(s, &module)) {
                return;
            }
            out.push((
                file.to_string(),
                crate::Diagnostic::error(
                    "P0621",
                    t.range,
                    format!(
                        "`{}` is `{module}`'s, an optional dependency: it exists only inside `if mod {}`",
                        t.text,
                        module.replace('-', "_")
                    ),
                )
                .help(format!(
                    "use it inside `if mod {} {{ … }}`, which runs when `{module}` is loaded",
                    module.replace('-', "_")
                )),
            ));
        });
    }
    out
}

/// A function a dependency's surface lists: a `pub fn` of one of its `pub`
/// components, its signature as the mod being built names its types, and whether
/// it computes only [H3, X4]: what a call of it from this mod does, and what the
/// host's rules may name of it. Its body stays with its mod.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DepFn {
    /// The dependency, by its id (`base-logic`).
    pub module: String,
    pub component: String,
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub computes_only: bool,
}

/// The functions dependency `module`'s surface lists ([`crate::Interface`]): its
/// text and that text's tree. A function whose types the mod being built can't
/// name is left out: no place a brain file has could take it.
pub fn surface_fns(
    prelude: &HostPrelude,
    module: &str,
    text: &str,
    tree: &patina_syntax::SyntaxNode,
) -> Vec<DepFn> {
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let words = prelude.words();
    for c in words.items(sf, KindClass::Attached) {
        let Some(component) = c.name() else { continue };
        for m in c.members() {
            let ast::Member::Fn(f) = m else { continue };
            let Some(name) = f.name() else { continue };
            let mut diags = Vec::new();
            let mut ty = |t: Option<ast::TypeRef<'_>>| {
                t.and_then(|t| crate::items::written_type(prelude, &[], t, &mut diags))
                    .filter(|t| !t.is_error())
            };
            let params: Option<Vec<Ty>> = f.params().map(|p| ty(p.ty())).collect();
            let ret = match f.ret() {
                Some(r) => ty(Some(r)),
                None => Some(Ty::Unit),
            };
            let (Some(params), Some(ret)) = (params, ret) else {
                continue;
            };
            // The surface marks one that computes only on its line.
            let start = f.range().start as usize;
            let line = text[start..].lines().next().unwrap_or("");
            out.push(DepFn {
                module: module.to_string(),
                component: component.text.clone(),
                name: name.text.clone(),
                params,
                ret,
                computes_only: line.contains(COMPUTES_ONLY),
            });
        }
    }
    out
}
