//! What a save does to a running game (decisions O5; the engine's live state
//! migration, as built). Each build is compared with the code the game runs, and an
//! edit the engine can't apply live, or one that loses saved values, is reported at
//! its line before the package is written, so `patina watch` (and later the studio,
//! before the save) says it first:
//!
//! | The edit | The engine | Here |
//! |---|---|---|
//! | a new component, or a component's first synced var or first setting (a new part) | refuses: "a component was added", needs a restart | warning `P0970` at the component or member |
//! | a mod permission added or removed | refuses: needs a restart | warning `P0970` at the component |
//! | a new amount type | its data file loads at the next start | warning `P0970` at the amount |
//! | a var moved to another audience (`var` to `sync var`) | resets it on every copy | warning `P0971` at the var |
//! | a var's type changed in a way that doesn't widen, with no `upgrade` | resets it on every copy | warning `P0971` at the var |
//! | a var removed (no `was` names it) | drops its value from every copy | warning `P0972` at the component |
//! | a component removed (its script emptied, deleted or renamed away) | takes it off every entity, its values with it | warning `P0972` at the file it was in |
//!
//! Everything else applies live: new vars start at their starting value, `was`
//! names carry values over, safe widenings convert, an `upgrade` runs on each copy.

use std::collections::{BTreeMap, BTreeSet};

use patina_manifold::decls::{parts, snake};
use patina_manifold::package::ShapeLedger;
use patina_sema::{ComponentSig, Diagnostic, Names};

/// The shape of a mod as the engine sees it at a reload: its parts with their
/// fields, the permissions it uses and its amount types.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReloadShape {
    /// Each part, by local id: its fields as (name, type).
    pub parts: BTreeMap<String, Vec<(String, String)>>,
    /// Each component, by its base part's local id: its name and the file that
    /// declares it. Empty when not known (a shape read from the ledger, which is
    /// every part there ever was, not what a game runs).
    pub components: BTreeMap<String, (String, String)>,
    /// The permissions it uses; `None` when not known (a shape read from the
    /// ledger).
    pub uses: Option<Vec<String>>,
    /// Its amount types; `None` when not known.
    pub amounts: Option<Vec<String>>,
}

impl ReloadShape {
    /// The shape of a build's components.
    pub fn of(
        components: &[ComponentSig],
        names: &dyn Names,
        uses: &[String],
        amounts: &[String],
    ) -> Self {
        let mut out = ReloadShape {
            uses: Some(uses.to_vec()),
            amounts: Some(amounts.to_vec()),
            ..Default::default()
        };
        for c in components {
            if c.is_component() {
                out.components
                    .insert(snake(&c.name), (c.name.clone(), c.file.clone()));
            }
            for p in parts(c) {
                let fields = p
                    .vars
                    .iter()
                    .map(|&i| {
                        let (n, t, _) = p.member(c, i);
                        (n.to_string(), t.name(names))
                    })
                    .collect();
                out.parts.insert(p.local_id.clone(), fields);
            }
        }
        out
    }

    /// The shape the shape ledger last recorded: what the last build that wrote
    /// the package gave the game (parts only).
    pub fn from_ledger(ledger: &ShapeLedger) -> Self {
        let mut out = ReloadShape::default();
        for part in ledger.parts() {
            if let Some((_, shape)) = ledger.rows(&part).last() {
                let fields = shape
                    .split(',')
                    .filter(|f| !f.is_empty())
                    .filter_map(|f| f.split_once(':'))
                    .map(|(n, t)| (n.to_string(), t.to_string()))
                    .collect();
                out.parts.insert(part, fields);
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

/// Whether a value of type `from` converts to `to` by itself (the engine's safe
/// widenings): `int` to `float`, `T` to `T?`.
fn widens(from: &str, to: &str) -> bool {
    from == to
        || (from == "int" && to == "float")
        || to.strip_suffix('?').is_some_and(|inner| inner == from)
}

/// Compare a build with the shape the game runs: one diagnostic per edit that needs
/// a restart or loses saved values.
pub fn check(
    before: &ReloadShape,
    after: &ReloadShape,
    components: &[ComponentSig],
    names: &dyn Names,
    amount_ranges: &[(String, patina_syntax::TextRange, String)],
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if before.is_empty() {
        return out;
    }
    let restart = |range, what: String| {
        Diagnostic::warning("P0970", range, format!("this edit needs a restart: {what}"))
            .help("the running game keeps the code it has until it restarts; the edit is saved and applies then")
    };
    for c in components.iter().filter(|c| c.is_component()) {
        let base = snake(&c.name);
        let known = before.parts.contains_key(&base);
        let file = c.file.as_str();
        if !known {
            out.push(
                restart(
                    c.name_range,
                    format!(
                        "`{}` is a new component, and the engine adds components only at a start",
                        c.name
                    ),
                )
                .in_file(file),
            );
            continue;
        }
        // Where each var was before: (part, type).
        let mut was_at: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
        for (part, fields) in &before.parts {
            if part != &base && !part.starts_with(&format!("{base}--")) {
                continue;
            }
            for (n, t) in fields {
                was_at.insert(n.as_str(), (part.as_str(), t.as_str()));
            }
        }
        for p in parts(c) {
            if before.parts.contains_key(&p.local_id) {
                continue;
            }
            // A part the running code doesn't have: its first member makes it.
            let Some(&first) = p.vars.first() else {
                continue;
            };
            let (name, range) = if p.settings {
                (c.settings[first].name.clone(), c.settings[first].name_range)
            } else {
                (c.vars[first].name.clone(), c.vars[first].name_range)
            };
            let what = if p.settings {
                format!("`{name}` is `{}`'s first setting", c.name)
            } else {
                format!("`{name}` is `{}`'s first var for this audience", c.name)
            };
            out.push(
                restart(
                    range,
                    format!(
                        "{what}, which adds a part (`{}`) to the component",
                        p.local_id
                    ),
                )
                .in_file(file),
            );
        }
        let mut kept: BTreeSet<&str> = BTreeSet::new();
        for p in parts(c).iter().filter(|p| !p.settings) {
            for &i in &p.vars {
                let v = &c.vars[i];
                let ty = v.ty.name(names);
                let from = std::iter::once(v.name.as_str())
                    .chain(v.was.iter().map(String::as_str))
                    .find_map(|n| was_at.get(n).map(|at| (n, *at)));
                let Some((old_name, (old_part, old_ty))) = from else {
                    continue;
                };
                kept.insert(old_name);
                if old_part != p.local_id {
                    out.push(
                        Diagnostic::warning(
                            "P0971",
                            v.name_range,
                            format!(
                                "`{}` moves to another audience, so every copy starts it again at its starting value",
                                v.name
                            ),
                        )
                        .help("each audience is saved apart (O5): a var that changes who sees it is a new var")
                        .in_file(file),
                    );
                } else if !widens(old_ty, &ty) && c.upgrade.is_none() {
                    out.push(
                        Diagnostic::warning(
                            "P0971",
                            v.name_range,
                            format!(
                                "`{}` was {} and is now {}: every copy starts it again at its starting value",
                                v.name,
                                article(old_ty),
                                article(&ty)
                            ),
                        )
                        .help(format!(
                            "to carry the value over, add `upgrade(old) {{ if let before = old.{old_name} {{ {} = … }} }}`",
                            v.name
                        ))
                        .in_file(file),
                    );
                }
            }
        }
        let dropped: Vec<&str> = was_at
            .iter()
            .filter(|(n, (part, _))| !kept.contains(*n) && !part.ends_with("--settings"))
            .map(|(n, _)| *n)
            .collect();
        if !dropped.is_empty() {
            out.push(
                Diagnostic::warning(
                    "P0972",
                    c.name_range,
                    format!(
                        "every copy of `{}` loses {}: no var has {} any more",
                        c.name,
                        dropped
                            .iter()
                            .map(|n| format!("`{n}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                        if dropped.len() == 1 {
                            "its name"
                        } else {
                            "their names"
                        }
                    ),
                )
                .help("if a var was renamed, name its old name: `var load = 0.0 was items_on_belt`")
                .in_file(file),
            );
        }
    }
    // A component the game runs that no script declares any more. The engine applies
    // that live: it takes the component off every entity. A script seen half saved
    // looks the same, so say it before the package is written.
    for (base, (name, file)) in &before.components {
        if after.components.contains_key(base) {
            continue;
        }
        let vars: Vec<String> = before
            .parts
            .iter()
            .filter(|(part, _)| {
                (*part == base || part.starts_with(&format!("{base}--")))
                    && !part.ends_with("--settings")
            })
            .flat_map(|(_, fields)| fields.iter().map(|(n, _)| format!("`{n}`")))
            .collect();
        let with = match vars.is_empty() {
            true => String::new(),
            false => format!(", and its {} with it", vars.join(", ")),
        };
        out.push(
            Diagnostic::warning(
                "P0972",
                patina_syntax::TextRange::default(),
                format!(
                    "this save removes the component `{name}`: every entity that has one loses it{with}"
                ),
            )
            .help("if its script is only being saved or moved, save again before the game reloads; a component that comes back later needs a restart")
            .in_file(file),
        );
    }
    if let (Some(a), Some(b)) = (&before.uses, &after.uses)
        && a != b
        && let Some(c) = components.first()
    {
        out.push(
            restart(
                c.name_range,
                "the mod's permissions (`[permissions] uses` in mod.toml) changed".to_string(),
            )
            .in_file(&c.file),
        );
    }
    if let (Some(a), Some(b)) = (&before.amounts, &after.amounts) {
        for (name, range, file) in amount_ranges {
            if b.contains(name) && !a.contains(name) {
                out.push(
                    restart(
                        *range,
                        format!(
                            "`{name}` is a new amount type, whose kind the engine reads at a start"
                        ),
                    )
                    .in_file(file),
                );
            }
        }
    }
    out
}

fn article(ty: &str) -> String {
    let vowel = ty.chars().next().is_some_and(|c| "aeiouAEIOU".contains(c));
    format!("{} {ty}", if vowel { "an" } else { "a" })
}
