//! A mod's `pub` surface [X4, X6]: what a mod that depends on it is checked and built
//! against, and nothing else of it.
//!
//! The surface is declarations, written as Patina: every `pub` enum, every `pub`
//! struct's fields, and every `pub` trait whole, a default's code included (a
//! default is compiled into each offerer, so it is part of what the trait says).
//! A dependent reads this text as one more file whose types are in scope
//! ([`crate::prelude::declare_types_from`]); it never sees the dependency's trees,
//! bodies or private items. Today the text is made from the dependency's scripts
//! ([`Interface::of`]); a built package can carry the same text later, and a
//! dependent built against a mod it has no source for reads it from there.

use patina_syntax::{SyntaxNode, ast};

/// The `pub` surface of the mod `module`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Interface {
    /// The mod's id (`base`).
    pub module: String,
    /// Its `pub` declarations, as Patina source.
    pub text: String,
}

impl Interface {
    /// The surface of a mod that declares nothing `pub` (a data pack, say).
    pub fn empty(module: &str) -> Interface {
        Interface {
            module: module.to_string(),
            text: String::new(),
        }
    }

    /// The path a dependent knows the surface by: where a default's code is, for
    /// its lines and the file's record in the debug section.
    pub fn path(&self) -> String {
        format!("deps/{}.pta", self.module)
    }

    /// The surface of `module`, from its scripts: each `(path, text, tree)`, in
    /// path order. Positions and private items leave no trace in it, so an edit
    /// that changes nothing `pub` gives the same surface.
    pub fn of(module: &str, files: &[(&str, &str, &SyntaxNode)]) -> Interface {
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
            items.sort_by_key(|(at, _)| *at);
            for (_, item) in items {
                text.push_str(&item);
                text.push_str("\n\n");
            }
        }
        Interface {
            module: module.to_string(),
            text,
        }
    }
}
