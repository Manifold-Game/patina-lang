//! What a mod's calls need of the platform, against what its `mod.toml` asks for
//! under `[permissions] uses` [FL C09]. The engine refuses a call whose permission
//! node the mod doesn't list, and the run fails at that call in the game; the build
//! says so first, at the call, naming the node, with the fix that adds it.
//!
//! Only what always needs a node is said: a host function the prelude marks
//! `needs "node"` (with `when param`, only a call that gives that argument something
//! other than `none`), and a write to a block's properties, which needs the node the
//! host names for it. What depends on the run is the engine's to refuse: who caused
//! it (`build.act-as-player`), whose creature it is (`look_at`'s `entity.others`), a
//! bag's layout (`container.access`), and the nodes a game module holds without
//! asking (`message.send` and the script host's others).

use patina_syntax::TextRange;

use crate::diag::{Diagnostic, Edit};
use crate::prelude::HostPrelude;
use crate::thir::{ExprKind, Node, Place, Stmt, TypedBody, walk};
use crate::ty::Ty;

/// A body to check, with the file its code is in (as the mod names it).
pub struct BodyIn<'a> {
    pub body: &'a TypedBody,
    pub file: &'a str,
}

/// What the build knows of the mod's permissions.
pub struct Asked<'a> {
    /// The nodes its `mod.toml` lists under `[permissions] uses`.
    pub uses: &'a [String],
    /// Its `mod.toml`, for the fix that adds a node; none when the build has no file.
    pub manifest: Option<&'a str>,
    /// The node a write to a block's properties needs (Manifold's `build.state`).
    pub block_state: &'a str,
}

/// One error for each node a file's code needs and the mod doesn't ask for, at the
/// first place in that file that needs it.
pub fn check(prelude: &HostPrelude, bodies: &[BodyIn<'_>], asked: &Asked<'_>) -> Vec<Diagnostic> {
    // (file, node) → the first place, and what needs it there.
    let mut first: Vec<(&str, String, TextRange, String)> = Vec::new();
    for b in bodies {
        let mut found: Vec<(String, TextRange, String)> = Vec::new();
        walk(&b.body.stmts, &mut |n| {
            match n {
                Node::Expr(e) => {
                    if let ExprKind::HostCall { binding, args, .. } = &e.kind
                        && let Some(m) = prelude.binding(*binding)
                        && let Some(needs) = &m.needs
                        && needs.when.is_none_or(|i| {
                            args.get(i)
                                .is_some_and(|a| !matches!(a.kind, ExprKind::None))
                        })
                    {
                        let what = match (needs.when, m.params.get(needs.when.unwrap_or(0))) {
                            (Some(_), Some(p)) => {
                                format!("`{}` with `{}:`", call_name(prelude, m), p.name)
                            }
                            _ => format!("`{}`", call_name(prelude, m)),
                        };
                        found.push((needs.node.clone(), e.range, what));
                    }
                }
                Node::Stmt(Stmt::Assign {
                    place: Place::BlockProp(_),
                    range,
                    ..
                }) => found.push((
                    asked.block_state.to_string(),
                    *range,
                    "changing a block's properties".to_string(),
                )),
                _ => {}
            }
            true
        });
        for (node, range, what) in found {
            if asked.uses.iter().any(|u| *u == node) {
                continue;
            }
            match first
                .iter_mut()
                .find(|(f, n, ..)| *f == b.file && *n == node)
            {
                Some(entry) if range.start < entry.2.start => {
                    entry.2 = range;
                    entry.3 = what;
                }
                Some(_) => {}
                None => first.push((b.file, node, range, what)),
            }
        }
    }
    first.sort_by(|a, b| (a.0, a.2.start).cmp(&(b.0, b.2.start)));
    first
        .into_iter()
        .map(|(file, node, range, what)| {
            let mut d = Diagnostic::error(
                "P0445",
                range,
                format!(
                    "{what} needs `{node}`, which mod.toml doesn't ask for under `[permissions] uses`"
                ),
            )
            .help(
                "without it the engine refuses the call, and the run fails there in the game",
            );
            if let Some(manifest) = asked.manifest {
                d = d.fix_edits(
                    format!("Add {node} to mod.toml"),
                    vec![add_use(manifest, &node)],
                );
            }
            d.in_file(file)
        })
        .collect()
}

/// A host function's name with its receiver's type: `ItemStack.mint`, `World.spawn`.
fn call_name(prelude: &HostPrelude, m: &crate::prelude::HostMember) -> String {
    let receiver = match m.receiver {
        Ty::Host(h) => prelude.type_name(h.id),
        Ty::Unit => return m.name.clone(),
        other => other.to_string(),
    };
    format!("{receiver}.{}", m.name)
}

/// The edit to `mod.toml` that adds `node` to `[permissions] uses`: into the list
/// when there is one, as a `uses` line under `[permissions]` when there is that
/// section alone, else as the section at the end.
pub fn add_use(manifest: &str, node: &str) -> Edit {
    let quoted = format!("\"{node}\"");
    let edit = |at: usize, insert: String| Edit {
        range: TextRange::empty(at as u32),
        insert,
        file: Some("mod.toml".to_string()),
    };
    let mut offset = 0;
    let mut section = String::new();
    // Where a line could go under `[permissions]`: after its header.
    let mut after_header: Option<(usize, bool)> = None;
    for line in manifest.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let code = line.split('#').next().unwrap_or("").trim();
        if code.starts_with('[') {
            section = code.trim_matches(['[', ']']).trim().to_string();
            if section == "permissions" {
                after_header = Some((offset, line.ends_with('\n')));
            }
            continue;
        }
        if section != "permissions" {
            continue;
        }
        let Some(rest) = code.strip_prefix("uses") else {
            continue;
        };
        if !rest.trim_start().starts_with('=') {
            continue;
        }
        let Some(open) = line.find('[').map(|i| start + i) else {
            continue;
        };
        let Some(close) = manifest[open..].find(']').map(|i| open + i) else {
            continue;
        };
        let inner = manifest[open + 1..close].trim_end();
        return if inner.trim().is_empty() {
            edit(open + 1, quoted)
        } else if inner.ends_with(',') {
            edit(open + 1 + inner.len(), format!(" {quoted},"))
        } else {
            edit(open + 1 + inner.len(), format!(", {quoted}"))
        };
    }
    match after_header {
        Some((at, true)) => edit(at, format!("uses = [{quoted}]\n")),
        Some((at, false)) => edit(at, format!("\nuses = [{quoted}]\n")),
        None => {
            let gap = if manifest.is_empty() || manifest.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            edit(
                manifest.len(),
                format!("{gap}\n[permissions]\nuses = [{quoted}]\n"),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::add_use;

    fn added(manifest: &str, node: &str) -> String {
        let e = add_use(manifest, node);
        let at = e.range.start as usize;
        assert_eq!(e.file.as_deref(), Some("mod.toml"));
        format!("{}{}{}", &manifest[..at], e.insert, &manifest[at..])
    }

    #[test]
    fn a_node_goes_into_the_uses_list() {
        let m = "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"entity.others\"]\n";
        assert_eq!(
            added(m, "item.give"),
            "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"entity.others\", \"item.give\"]\n"
        );
        let m = "[permissions]\nuses = []\n";
        assert_eq!(
            added(m, "item.give"),
            "[permissions]\nuses = [\"item.give\"]\n"
        );
        let m = "[permissions]\nuses = [\n    \"a\",\n]\n";
        assert_eq!(
            added(m, "b"),
            "[permissions]\nuses = [\n    \"a\", \"b\",\n]\n"
        );
    }

    #[test]
    fn a_section_or_a_line_is_added_when_there_is_none() {
        let m = "[package]\nid = \"m\"\n";
        assert_eq!(
            added(m, "build.state"),
            "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"build.state\"]\n"
        );
        let m = "[package]\nid = \"m\"";
        assert_eq!(
            added(m, "build.state"),
            "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"build.state\"]\n"
        );
        let m = "[permissions]\n# what it may do\n\n[runtime]\n";
        assert_eq!(
            added(m, "x.y"),
            "[permissions]\nuses = [\"x.y\"]\n# what it may do\n\n[runtime]\n"
        );
        // A `uses` in another section is not the one.
        let m = "[other]\nuses = [\"z\"]\n";
        assert_eq!(
            added(m, "x.y"),
            "[other]\nuses = [\"z\"]\n\n[permissions]\nuses = [\"x.y\"]\n"
        );
    }
}
