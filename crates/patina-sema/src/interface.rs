//! A mod's `pub` surface [X4, X6]: what a mod that depends on it is checked and built
//! against, and nothing else of it.
//!
//! The surface is declarations, written as Patina: every `pub` enum, every `pub`
//! struct's fields, and every `pub` trait whole, a default's code included (a
//! default is compiled into each offerer, so it is part of what the trait says).
//! And each `pub` component's `pub` functions, as signatures without bodies, each
//! marked `// computes only` when it and everything it calls changes nothing
//! [H3]: what a dependent's brain file may name as `Script("mod:name")`, checked
//! there by its shape and that verdict [H2, X4]; and `// waits` when it waits, so a
//! dependent's call knows it must wait with it [M3].
//! A dependent reads this text as one more file whose types are in scope
//! ([`crate::prelude::declare_types_from`]); it never sees the dependency's trees,
//! bodies or private items. Today the text is made from the dependency's scripts
//! ([`Interface::of`]); a built package can carry the same text later, and a
//! dependent built against a mod it has no source for reads it from there.

use std::collections::BTreeSet;

use patina_syntax::{SyntaxNode, SyntaxToken, ast};

/// How the surface marks a function that computes only [H3].
pub const COMPUTES_ONLY: &str = "// computes only";

/// How the surface marks a function that waits, which a dependent's call must wait
/// for with it [M3, X4].
pub const WAITS: &str = "// waits";

/// The functions of `text` (a surface) whose line carries `mark`, by component and
/// function name: how a dependent reads [`WAITS`] and [`COMPUTES_ONLY`] back.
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

impl Interface {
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

    /// The surface of `module`, from its scripts: each `(path, text, tree)`, in
    /// path order. Positions and private items leave no trace in it, so an edit
    /// that changes nothing `pub` gives the same surface. `computes` are the
    /// functions that compute only, by component and function name, from the
    /// mod's check ([`crate::hooks`]); a function not among them is taken to
    /// change things.
    pub fn of(
        module: &str,
        files: &[(&str, &str, &SyntaxNode)],
        computes: &BTreeSet<(String, String)>,
        waits: &BTreeSet<(String, String)>,
    ) -> Interface {
        let mut text = String::new();
        // The mod's own traits that aren't `pub`: a dependent can't name them, so a
        // component's offer of one stays off its surface.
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
            for e in sf.enums().filter(|e| e.is_pub()) {
                items.push((e.range().start, slice(e.syntax()).to_string()));
            }
            // A `pub` amount type: a dependent names it, mints it where the owner
            // grants that, and passes it to the owner's functions [X4; rung 13].
            for a in sf.amounts().filter(|a| a.is_pub()) {
                items.push((a.syntax().range.start, slice(a.syntax()).to_string()));
            }
            for t in sf.traits().filter(|t| t.is_pub()) {
                items.push((t.range().start, slice(t.syntax()).to_string()));
            }
            for s in sf.structs().filter(|s| s.is_pub()) {
                let Some(name) = s.name() else { continue };
                // Its fields, with their defaults. What it offers and its
                // functions are code, which stays with its mod.
                let mut item = format!("{}pub struct {} {{\n", deprecated(s.syntax()), name.text);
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
            for c in sf.components() {
                let is_pub = c.is_pub();
                let Some(name) = c.name().filter(|_| is_pub && c.client().is_none()) else {
                    continue;
                };
                let mut fns = String::new();
                for m in c.members() {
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
                        "{}pub component {}{offers} {{\n{fns}}}",
                        deprecated(c.syntax()),
                        name.text
                    ),
                ));
            }
            items.sort_by_key(|(at, _)| *at);
            for (_, item) in items {
                text.push_str(&item);
                text.push_str("\n\n");
            }
        }
        Interface {
            module: module.to_string(),
            text,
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
pub fn contract_check(tree: &SyntaxNode) -> Vec<crate::Diagnostic> {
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
            K::Component => "a component",
            K::BlockItem => "a block",
            K::BrushItem => "a brush",
            K::GizmoItem => "a gizmo",
            K::ExtendItem => "an `extend`",
            K::AmountItem => "an amount",
            K::DataItem => "a data kind",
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
    components: &[crate::items::ComponentSig],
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
                .find(|c| c.is_component() && c.name == name)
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
