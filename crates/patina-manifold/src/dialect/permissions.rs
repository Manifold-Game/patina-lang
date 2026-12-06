//! What a mod's calls need of the platform, against what its `mod.toml` asks for
//! under `[permissions] uses` [FL C09]. The engine refuses a call whose permission
//! node the mod doesn't list, and the run fails at that call in the game; the build
//! says so first, at the call, naming the node, with the fix that adds it.
//!
//! Only what always needs a node is said: a host function the prelude marks
//! `needs "node"` (with `when param`, only a call that gives that argument something
//! other than `none`), a write to a block's properties, which needs the node the
//! host names for it, and an edit in code a player's run can reach (a `use`, a
//! `request`, a block's placing, breaking or neighbour's change, and every call
//! those make or start): it acts as that player [B6], which needs
//! `build.act-as-player`, and `build.edit` lent to them for an edit that changes
//! cells. A node the mod holds without asking ([`Asked::held`]: a game module's
//! script host nodes, such as `world.manage`) is never asked of it; any other mod
//! lists it. What depends on the run otherwise is the engine's to refuse: whose
//! creature it is (`look_at`'s `entity.others`) and a bag's layout
//! (`container.access`).

use crate::kinds::ManifoldKinds;
use patina_syntax::TextRange;

use std::collections::BTreeSet;

use patina_sema::diag::{Diagnostic, Edit};
use patina_sema::items::UnitSig;
use patina_sema::prelude::HostPrelude;
use patina_sema::thir::{ExprKind, Node, Place, Stmt, TypedBody, walk};
use patina_sema::ty::Ty;

/// A body to check, with the file its code is in (as the mod names it), and whose
/// it is: its component (by index) and which of its members.
pub struct BodyIn<'a> {
    pub body: &'a TypedBody,
    pub file: &'a str,
    pub component: usize,
    pub of: Of,
}

/// Which member of its component a body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Handler(usize),
    /// A function, or a copy of a generic one, by the function's index.
    Fn(usize),
    /// Anything else: nothing a player's run reaches.
    Other,
}

/// The node a mod lists to make an edit as a player [B6].
pub const ACT_AS_PLAYER: &str = "build.act-as-player";
/// The node an edit that changes cells needs, the mod's lent to the player [B6].
pub const BUILD_EDIT: &str = "build.edit";

/// Whether a run of handler `h` of `c` can be one a player caused, and so act as
/// them: a request, a use, or a block's placing, breaking or neighbour's change,
/// which name the player who did it [B6; blocks-1].
pub fn caused_by_a_player(c: &UnitSig, h: &patina_sema::items::HandlerSig) -> bool {
    h.request.is_some()
        || (h.script.is_none()
            && matches!(
                h.event.as_str(),
                "use" | "touch" | "given" | "press" | "release"
            ))
        || (c.is_block()
            && h.script.is_none()
            && matches!(h.event.as_str(), "placed" | "broken" | "neighbour_changed"))
}

/// Whether another mod can call function `f` of `c`, and so a run a player caused
/// there can reach it: the player follows the call [B6; the owner's Q34 and Q38,
/// 2026-12-05]. A `pub fn` that isn't `internal`, a struct's `acts` function, and
/// a function of a trait another mod may call through (its own `pub` one or a
/// dependency's), written or a default.
pub fn called_by_other_mods(
    prelude: &HostPrelude,
    c: &UnitSig,
    f: &patina_sema::items::FnSig,
) -> bool {
    (f.public && !f.internal)
        || f.acts
        || f.default_of.is_some()
        || c.offers.iter().any(|(t, _)| {
            prelude.traits.get(usize::from(*t)).is_some_and(|t| {
                (t.public || prelude.is_foreign(&t.name)) && t.fns.iter().any(|g| g.name == f.name)
            })
        })
}

/// For each of `bodies`, whether a run a player caused can reach it: a handler
/// [`caused_by_a_player`], a function another mod can call
/// ([`called_by_other_mods`]), and every function such a body calls or starts, so
/// on.
pub fn player_runs(
    prelude: &HostPrelude,
    components: &[UnitSig],
    bodies: &[BodyIn<'_>],
) -> Vec<bool> {
    let mut reached: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut todo: Vec<usize> = bodies
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            let Some(c) = components.get(b.component) else {
                return false;
            };
            match b.of {
                Of::Handler(hi) => c.handlers.get(hi).is_some_and(|h| caused_by_a_player(c, h)),
                Of::Fn(fi) => c
                    .fns
                    .get(fi)
                    .is_some_and(|f| c.foreign.is_none() && called_by_other_mods(prelude, c, f)),
                Of::Other => false,
            }
        })
        .map(|(i, _)| i)
        .collect();
    let mut seen: Vec<bool> = vec![false; bodies.len()];
    for &i in &todo {
        seen[i] = true;
    }
    while let Some(i) = todo.pop() {
        let mut next = Vec::new();
        walk(&bodies[i].body.stmts, &mut |n| {
            if let Node::Expr(e) = n
                && let ExprKind::Call {
                    component, func, ..
                }
                | ExprKind::Start {
                    component, func, ..
                } = &e.kind
            {
                next.push((*component as usize, *func));
            }
            true
        });
        for key in next {
            if !reached.insert(key) {
                continue;
            }
            for (j, b) in bodies.iter().enumerate() {
                if !seen[j] && b.component == key.0 && b.of == Of::Fn(key.1) {
                    seen[j] = true;
                    todo.push(j);
                }
            }
        }
    }
    seen
}

/// The prelude's edits that act as the run's player in a run one caused, and
/// whether each changes cells (and so needs [`BUILD_EDIT`] lent too): `can_edit`
/// only asks [B6; world-fill].
const ACTING: [(&str, bool); 6] = [
    ("guest:world.set_block", true),
    ("guest:world.break_block", true),
    ("guest:world.fill", true),
    ("guest:world.replace", true),
    ("guest:edit.revert", true),
    ("guest:world.can_edit", false),
];

/// What the build knows of the mod's permissions.
pub struct Asked<'a> {
    /// The nodes its `mod.toml` lists under `[permissions] uses`.
    pub uses: &'a [String],
    /// The nodes it holds without listing them, by the kind of mod it is (the host's
    /// say: a Manifold game module's script host nodes): never asked of it.
    pub held: &'a [&'a str],
    /// Its `mod.toml`, for the fix that adds a node; none when the build has no file.
    pub manifest: Option<&'a str>,
    /// The node a write to a block's properties needs (Manifold's `build.state`).
    pub block_state: &'a str,
}

/// One error for each node a file's code needs and the mod doesn't ask for, at the
/// first place in that file that needs it.
pub fn check(
    prelude: &HostPrelude,
    components: &[UnitSig],
    bodies: &[BodyIn<'_>],
    asked: &Asked<'_>,
) -> Vec<Diagnostic> {
    // (file, node) → the first place, and what needs it there.
    let mut first: Vec<(&str, String, TextRange, String)> = Vec::new();
    // (a limit, its name, where, the file) for each node or limit named by its text.
    let mut named: Vec<(bool, String, TextRange, &str)> = Vec::new();
    let players = player_runs(prelude, components, bodies);
    for (b, player) in bodies.iter().zip(players) {
        let mut found: Vec<(String, TextRange, String)> = Vec::new();
        walk(&b.body.stmts, &mut |n| {
            match n {
                // A node or a limit a script names by its text (`player.may("x")`,
                // `player.limit("x")`, `world.protect(area, unless: "x")`): one the
                // mod declares or lists [TIER-2 A2, A7].
                Node::Expr(e)
                    if let ExprKind::HostCall { binding, args, .. } = &e.kind
                        && let Some(m) = prelude.binding(*binding)
                        && let Some(
                            t @ ("guest:player.may" | "guest:player.limit" | "guest:world.protect"),
                        ) = m.target.as_deref()
                        && let at = usize::from(t == "guest:world.protect")
                        && let Some(ExprKind::Str(name)) = args.get(at).map(|a| &a.kind) =>
                {
                    named.push((t == "guest:player.limit", name.clone(), e.range, b.file));
                }
                Node::Expr(e) => {
                    if let ExprKind::HostCall { binding, args, .. } = &e.kind
                        && let Some(m) = prelude.binding(*binding)
                    {
                        // An edit a player's run reaches acts as that player [B6].
                        if player
                            && let Some(&(_, changes)) =
                                ACTING.iter().find(|(t, _)| m.target.as_deref() == Some(*t))
                        {
                            let what = format!(
                                "`{}` in a run a player caused (a use, a touch, a gift, a press or a request, a call one starts, or a call from another mod's) acts as that player, so it",
                                call_name(prelude, m)
                            );
                            found.push((ACT_AS_PLAYER.to_string(), e.range, what.clone()));
                            if changes {
                                found.push((BUILD_EDIT.to_string(), e.range, what));
                            }
                        }
                        for needs in &m.needs {
                            let given = needs.when.is_none_or(|i| {
                                args.get(i)
                                    .is_some_and(|a| !matches!(a.kind, ExprKind::None))
                            });
                            if !given {
                                continue;
                            }
                            let what = match (needs.when, m.params.get(needs.when.unwrap_or(0))) {
                                (Some(_), Some(p)) => {
                                    format!("`{}` with `{}:`", call_name(prelude, m), p.name)
                                }
                                _ => format!("`{}`", call_name(prelude, m)),
                            };
                            found.push((needs.node.clone(), e.range, what));
                        }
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
            if asked.uses.contains(&node) || asked.held.contains(&node.as_str()) {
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
    let declared_nodes = asked.manifest.map(|t| declared(t, "permissions.declare"));
    let declared_limits = asked.manifest.map(|t| declared(t, "limits"));
    let mut unnamed = Vec::new();
    for (limit, name, range, file) in named {
        // The engine's form for a limit's name: no mod.toml can declare another.
        if limit && (name.split('.').count() < 3 || !name.ends_with(".max")) {
            unnamed.push(
                Diagnostic::error(
                    "P0442",
                    range,
                    format!(
                        "`{name}` is not a limit's name: a limit is named `<namespace>.<thing>.max`"
                    ),
                )
                .help(format!(
                    "name it as the engine names limits, `{}.max`, here and in mod.toml",
                    name.trim_end_matches(".max")
                ))
                .in_file(file),
            );
            continue;
        }
        let known = if limit {
            declared_limits.as_ref().is_none_or(|d| d.contains(&name)) || asked.uses.contains(&name)
        } else {
            declared_nodes.as_ref().is_none_or(|d| d.contains(&name)) || asked.uses.contains(&name)
        };
        if known {
            continue;
        }
        let (what, how) = if limit {
            (
                "limit",
                format!(
                    "declare it in mod.toml: `[[limits]]` with `name = \"{name}\"` and its `default`"
                ),
            )
        } else {
            (
                "permission",
                format!(
                    "declare it in mod.toml: `[[permissions.declare]]` with `name = \"{name}\"` and its `default`, or list a platform node under `[permissions] uses`"
                ),
            )
        };
        unnamed.push(
            Diagnostic::error(
                "P0442",
                range,
                format!("the {what} `{name}` is not one the mod declares or uses"),
            )
            .help(how)
            .in_file(file),
        );
    }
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
        .chain(unnamed)
        .collect()
}

/// The `name`s of a mod.toml's `[[table]]` entries, in order: the nodes it declares
/// (`permissions.declare`) or its limits (`limits`) [TIER-2 A2].
pub fn declared(manifest: &str, table: &str) -> Vec<String> {
    let header = format!("[[{table}]]");
    let mut inside = false;
    let mut out = Vec::new();
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            inside = line.replace(' ', "") == header;
            continue;
        }
        if inside
            && let Some(rest) = line.strip_prefix("name")
            && let Some(value) = rest.trim_start().strip_prefix('=')
        {
            out.push(value.trim().trim_matches('"').to_string());
        }
    }
    out
}

/// A host function's name with its receiver's type: `ItemStack.mint`, `World.spawn`.
fn call_name(prelude: &HostPrelude, m: &patina_sema::prelude::HostMember) -> String {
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
#[path = "../../tests/src/dialect/permissions_test.rs"]
mod tests;
