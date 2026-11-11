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
/// to `assets`.
pub fn add_data_file(assets: &mut Assets, path: &str, text: &str) {
    // Which archetype players join as, and what each archetype (or a patch of one)
    // carries: a component every player's body carries needs no `with` on a
    // `Player` [C2; decided under the owner's delegation, 2026-11-11]. [`finish`]
    // works out which.
    if path.starts_with("data/player/") {
        if let Some(a) = quoted_after(text, "archetype:") {
            assets.keys.insert(a, "player_archetype".into());
        }
        return;
    }
    if path.starts_with("data/archetypes/") {
        let owner = if path.ends_with(".update.ron") {
            quoted_after(text, "target:")
        } else {
            quoted_after(text, "id:")
        };
        if let Some(owner) = owner {
            for c in component_keys(text) {
                assets
                    .keys
                    .insert(format!("{owner}#{c}"), "archetype_component".into());
            }
        }
        if path.ends_with(".update.ron") {
            return;
        }
    }
    // Input actions are declared by key (`data/declarations/actions.ron`): a script
    // names one `@game:cast` [P1].
    if path.starts_with("data/declarations/") && text.contains("scope:") {
        let mut rest = text;
        while let Some(at) = rest.find("key:") {
            rest = &rest[at + 4..];
            let Some(s) = rest.trim_start().strip_prefix('"') else {
                continue;
            };
            if let Some(end) = s.find('"') {
                assets
                    .keys
                    .insert(s[..end].to_string(), "action".to_string());
            }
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
    let mut rest = text;
    while let Some(at) = rest.find("id:") {
        let word_before = rest[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        rest = &rest[at + 3..];
        if word_before {
            continue;
        }
        let trimmed = rest.trim_start();
        let Some(s) = trimmed.strip_prefix('"') else {
            continue;
        };
        if let Some(end) = s.find('"') {
            let key = &s[..end];
            let key = match (kind, key.split_once(':')) {
                // `test:opens_doors` is `@test:tag/opens_doors` in a script.
                ("tag", Some((ns, rest))) => format!("{ns}:tag/{}", rest.replace('.', "/")),
                _ => key.to_string(),
            };
            assets.keys.insert(key, kind.to_string());
        }
    }
}

/// The first quoted string after `label`.
fn quoted_after(text: &str, label: &str) -> Option<String> {
    let at = text.find(label)?;
    let rest = text[at + label.len()..].trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

/// The keys of the component entries in an archetype's text: each quoted
/// `"mod:name"` followed by `:` and a value.
fn component_keys(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('"') {
        let s = &rest[at + 1..];
        let Some(end) = s.find('"') else { break };
        let key = &s[..end];
        let after = s[end + 1..].trim_start();
        if key.contains(':') && !key.contains(' ') && after.starts_with(':') {
            out.push(key.to_string());
        }
        rest = &s[end + 1..];
    }
    out
}

/// After every data file is added: the components every player's body carries
/// (`player_component`), from the archetype players join as.
pub fn finish(assets: &mut Assets) {
    let players: Vec<String> = assets
        .keys
        .iter()
        .filter(|(_, k)| *k == "player_archetype")
        .map(|(a, _)| a.clone())
        .collect();
    let carried: Vec<String> = assets
        .keys
        .iter()
        .filter(|(_, k)| *k == "archetype_component")
        .filter_map(|(key, _)| {
            let (owner, c) = key.split_once('#')?;
            players.iter().any(|p| p == owner).then(|| c.to_string())
        })
        .collect();
    for c in carried {
        assets.keys.insert(c, "player_component".into());
    }
}

/// Add a mod's `assets.txt`.
pub fn add_listed(assets: &mut Assets, text: &str) {
    assets.keys.extend(Assets::parse(text).keys);
}
