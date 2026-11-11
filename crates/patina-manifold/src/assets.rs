//! The assets a mod can name with `@key` literals, read from Manifold data: each
//! entry a data file declares (`ItemKind(id: "test:brass_key", …)`) is an asset of the
//! kind its folder holds. The driver reads the files (a mod's own `data/` and its
//! dependencies'); this reads only their text, so the compiler needs no file system.
//!
//! Some kinds have no data in the engine yet (tags): a mod lists those in an
//! `assets.txt` beside its `mod.toml`, one `kind key` per line, which is added as it
//! is.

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
        _ => return None,
    })
}

/// Add the entries of one data file (`path` relative to the mod, `data/items/key.ron`)
/// to `assets`.
pub fn add_data_file(assets: &mut Assets, path: &str, text: &str) {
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
            assets.keys.insert(s[..end].to_string(), kind.to_string());
        }
    }
}

/// Add a mod's `assets.txt`.
pub fn add_listed(assets: &mut Assets, text: &str) {
    assets.keys.extend(Assets::parse(text).keys);
}
