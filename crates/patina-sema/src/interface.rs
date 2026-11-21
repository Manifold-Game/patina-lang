//! A mod's `pub` surface [X4, X6]: what a mod that depends on it is checked and built
//! against, and nothing else of it.
//!
//! The surface is declarations, written as Patina: every `pub` enum, every `pub`
//! struct's fields, and every `pub` trait whole, a default's code included (a
//! default is compiled into each offerer, so it is part of what the trait says).
//! And each `pub` component's `pub` functions, as signatures without bodies, each
//! marked `// computes only` when it and everything it calls changes nothing
//! [H3]: what a dependent's brain file may name as `Script("mod:name")`, checked
//! there by its shape and that verdict [H2, X4].
//! A dependent reads this text as one more file whose types are in scope
//! ([`crate::prelude::declare_types_from`]); it never sees the dependency's trees,
//! bodies or private items. Today the text is made from the dependency's scripts
//! ([`Interface::of`]); a built package can carry the same text later, and a
//! dependent built against a mod it has no source for reads it from there.

use std::collections::BTreeSet;

use patina_syntax::{SyntaxNode, ast};

/// How the surface marks a function that computes only [H3].
pub const COMPUTES_ONLY: &str = "// computes only";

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

    /// Whether `path` is a dependency's surface ([`Interface::path`]), whose
    /// functions are signatures: their code stays with their mod.
    pub fn is_surface(path: &str) -> bool {
        path.starts_with("deps/")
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
    ) -> Interface {
        Self::of_marked(module, files, computes, &std::collections::BTreeMap::new())
    }

    /// [`Interface::of`], with each function predicted code in another mod may call
    /// marked after its signature (`// predicted`), by holder and function name
    /// [K3; base-lib-4].
    pub fn of_marked(
        module: &str,
        files: &[(&str, &str, &SyntaxNode)],
        computes: &BTreeSet<(String, String)>,
        predictable: &std::collections::BTreeMap<(String, String), crate::items::Predictable>,
    ) -> Interface {
        let mut text = String::new();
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
                let mut item = format!("pub struct {} {{\n", name.text);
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
                let is_pub = c.syntax().tokens().next().is_some_and(|t| t.text == "pub");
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
                    fns.push_str(&format!("    pub fn {}({})", fname.text, params.join(", ")));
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
                    fns.push_str(&format!("{{PREDICTABLE:{}:{}}}", name.text, fname.text));
                    fns.push('\n');
                }
                items.push((
                    c.range().start,
                    format!("pub component {} {{\n{fns}}}", name.text),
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
