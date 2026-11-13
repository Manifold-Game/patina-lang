//! The assets a mod can name with `@key` literals, read from Manifold data: each
//! entry a data file declares (`ItemKind(id: "test:brass_key", …)`) is an asset of the
//! kind its folder holds. The driver reads the files (a mod's own `data/` and its
//! dependencies'); this reads only their text, so the compiler needs no file system.
//!
//! A tag is spelled with its kind in Patina (`@test:tag/opens_doors`) and with dots
//! in the host's data (`test:opens_doors`). A kind with no data in the engine can
//! still be listed in an `assets.txt` beside `mod.toml`, one `kind key` per line,
//! added as it is.

use patina_sema::Assets;

use crate::ron;

/// The asset kind of a data folder (`data/items/` holds items).
pub fn kind_of_folder(folder: &str) -> Option<&'static str> {
    Some(match folder {
        "items" => "item",
        "sound_events" => "sound",
        "effects" => "effect",
        "blocks" => "block",
        "archetypes" => "prefab",
        "team_kinds" => "team_kind",
        "loot_tables" => "loot_table",
        "damage_types" => "damage_type",
        "amount_kinds" => "amount",
        "tags" => "tag",
        _ => return None,
    })
}

/// Add the entries of one data file (`path` relative to the mod, `data/items/key.ron`)
/// to `assets`. The file is read as RON ([`crate::ron`]): what a comment or a
/// string says is not data.
pub fn add_data_file(assets: &mut Assets, path: &str, text: &str) {
    let toks = ron::tokens(text);
    // Which archetype players join as, and what each archetype (or a patch of one)
    // carries: a component every player's body carries needs no `with` on a
    // `Player` [C2; decided under the owner's delegation, 2026-11-11]. [`finish`]
    // works out which.
    if path.starts_with("data/player/") {
        if let Some(a) = first_field(&toks, "archetype") {
            assets.add("player_archetype", a);
        }
        return;
    }
    if path.starts_with("data/archetypes/") {
        let owner = if path.ends_with(".update.ron") {
            first_field(&toks, "target")
        } else {
            entry_ids(&toks).into_iter().next()
        };
        if let Some(owner) = owner {
            for c in component_keys(&toks) {
                assets.add("archetype_component", format!("{owner}#{c}"));
            }
        }
        if path.ends_with(".update.ron") {
            return;
        }
    }
    // Input actions are declared by key (`data/declarations/actions.ron`): a script
    // names one `@game:cast` [P1].
    if path.starts_with("data/declarations/") && toks.iter().any(|t| t.ident("scope")) {
        for t in ron::field_strings(&toks, "key") {
            assets.add("action", t.text().unwrap_or_default());
        }
        return;
    }
    let mut parts = path.split('/');
    if parts.next() != Some("data") {
        return;
    }
    let Some(kind) = parts.next().and_then(kind_of_folder) else {
        return;
    };
    for key in entry_ids(&toks) {
        let key = match (kind, key.split_once(':')) {
            // `test:opens_doors` is `@test:tag/opens_doors` in a script.
            ("tag", Some((ns, rest))) => format!("{ns}:tag/{}", rest.replace('.', "/")),
            _ => key,
        };
        assets.add(kind, key);
    }
}

/// The first string that is the value of field `name`.
fn first_field(toks: &[ron::Token], name: &str) -> Option<String> {
    ron::field_strings(toks, name)
        .first()
        .and_then(|t| t.text())
        .map(str::to_string)
}

/// The `id` of each entry of a data file: an `id: "…"` that stands directly in an
/// entry, never one of a record nested inside it.
fn entry_ids(toks: &[ron::Token]) -> Vec<String> {
    ron::field_strings(toks, "id")
        .into_iter()
        .filter(|t| ron::in_entry(t))
        .filter_map(|t| t.text().map(str::to_string))
        .collect()
}

/// The keys of the component entries in an archetype: each string `"mod:name"`
/// that is a map's key (a colon follows it).
fn component_keys(toks: &[ron::Token]) -> Vec<String> {
    toks.windows(2)
        .filter(|w| w[1].punct(':'))
        .filter_map(|w| w[0].text())
        .filter(|key| key.contains(':') && !key.contains(' '))
        .map(str::to_string)
        .collect()
}

/// After every data file is added: the components every player's body carries
/// (`player_component`), from the archetype players join as.
pub fn finish(assets: &mut Assets) {
    let players: Vec<String> = assets
        .iter()
        .filter(|(_, k)| *k == "player_archetype")
        .map(|(a, _)| a.to_string())
        .collect();
    let carried: Vec<String> = assets
        .iter()
        .filter(|(_, k)| *k == "archetype_component")
        .filter_map(|(key, _)| {
            let (owner, c) = key.split_once('#')?;
            players.iter().any(|p| p == owner).then(|| c.to_string())
        })
        .collect();
    for c in carried {
        assets.add("player_component", c);
    }
}

/// Add a mod's `assets.txt`.
pub fn add_listed(assets: &mut Assets, text: &str) {
    assets.extend(&Assets::parse(text));
}

/// An archetype that lists a component's base part without one of its other parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingPart {
    /// The archetype's key.
    pub archetype: String,
    /// The component's name in the scripts.
    pub component: String,
    /// The part it lacks, as data names it (`game:purse--public`).
    pub part: String,
    /// Every part of the component, as data names them.
    pub all: Vec<String>,
}

impl std::fmt::Display for MissingPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "archetype `{}` carries `{}` without its part `{}`: list every part of a component ({})",
            self.archetype,
            self.component,
            self.part,
            self.all
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

/// The archetypes in the catalog that carry a component of mod `mod_id` (its base
/// part) but not every part of it, patches included. A script component is one
/// thing to its author and several engine components in data; an entity made from
/// such an archetype starts without the missing part's vars (they read their
/// starting values, and the part is added on the first change). The driver reports
/// each at the data file.
pub fn archetypes_missing_parts(
    assets: &Assets,
    mod_id: &str,
    components: &[patina_sema::ComponentSig],
) -> Vec<MissingPart> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut carried: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (key, kind) in assets.iter() {
        if kind != "archetype_component" {
            continue;
        }
        if let Some((owner, part)) = key.split_once('#') {
            carried.entry(owner).or_default().insert(part);
        }
    }
    let mut out = Vec::new();
    for (archetype, has) in &carried {
        for c in components.iter().filter(|c| c.is_component()) {
            let all: Vec<String> = crate::decls::parts(c)
                .iter()
                .map(|p| p.key(mod_id))
                .collect();
            if !all.first().is_some_and(|base| has.contains(base.as_str())) {
                continue;
            }
            for part in &all {
                if !has.contains(part.as_str()) {
                    out.push(MissingPart {
                        archetype: archetype.to_string(),
                        component: c.name.clone(),
                        part: part.clone(),
                        all: all.clone(),
                    });
                }
            }
        }
    }
    out
}
