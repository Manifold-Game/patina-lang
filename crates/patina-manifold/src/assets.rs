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
        // A kind of world a realm opens (`realm.open_world(@game:crypt)`) [O8].
        "world_kinds" => "world_kind",
        "loot_tables" => "loot_table",
        "damage_types" => "damage_type",
        "amount_kinds" => "amount",
        "tags" => "tag",
        // A brain's style (`StyleDef(id: "game:tame", …)`): what `brain.style` is
        // set to [H6; creatures-1].
        "styles" => "style",
        // A block trait a pack declares (`Trait(id: "base:liquid", …)`): what a
        // brush asks a block [rung 16].
        "block_traits" => "trait",
        _ => return None,
    })
}

/// The kinds of the build's own bookkeeping, kept beside the real ones (which
/// archetype players join as, what each carries, an action's scope, a screen's
/// subject): no registry's, so no data key a dependent names.
const BOOKKEEPING: &[&str] = &[
    "player_archetype",
    "archetype_component",
    "player_component",
    "action_local",
    "action_button",
    "screen_subject",
];

/// Whether `(kind, key)` of a mod's own data, in its namespace `ns`, is one of its
/// public data keys: a key of a registry, which a dependent's data, scripts and saves
/// name, so a release's interface lists it and grading compares it [X6].
pub fn is_public_key(kind: &str, key: &str, ns: &str) -> bool {
    !BOOKKEEPING.contains(&kind)
        && !key.contains('#')
        && key.split_once(':').is_some_and(|(n, _)| n == ns)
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
    // Input contexts are declared by id (`data/declarations/contexts.ron`), each a
    // set of the game's actions with a cursor: client code switches one,
    // `me.input.enter(@game:placing)` [tier 1; owner, 2026-11-24].
    if path == "data/declarations/contexts.ron" {
        for t in ron::field_strings(&toks, "id") {
            assets.add("input_context", t.text().unwrap_or_default());
        }
        return;
    }
    // Input actions are declared by key (`data/declarations/actions.ron`): a script
    // names one `@game:cast` [P1].
    if path.starts_with("data/declarations/") && toks.iter().any(|t| t.ident("scope")) {
        for t in ron::field_strings(&toks, "key") {
            assets.add("action", t.text().unwrap_or_default());
        }
        // Each action's scope and kind, by its key, from the fields that stand in
        // its entry: a Local action is client code's alone, and a button has no
        // value to read [P1, D5; client-team].
        let mut key: Option<&str> = None;
        for w in toks
            .windows(3)
            .filter(|w| ron::in_entry(&w[0]) && w[1].punct(':'))
        {
            if w[0].ident("key") {
                key = w[2].text();
            } else if let Some(k) = key {
                if w[0].ident("scope") && w[2].ident("Local") {
                    assets.add("action_local", k);
                } else if w[0].ident("kind") && w[2].ident("Button") {
                    assets.add("action_button", k);
                }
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
    // `test:opens_doors` is `@test:tag/opens_doors` in a script.
    let named = |key: String| match (kind, key.split_once(':')) {
        ("tag", Some((ns, rest))) => format!("{ns}:tag/{}", rest.replace('.', "/")),
        _ => key,
    };
    for key in entry_ids(&toks) {
        assets.add(kind, named(key));
    }
    // The keys each entry was released under: the engine reads them as the entry
    // (with a warning), until its mod's next major version [X6].
    for (key, was) in entry_renames(&toks) {
        let key = named(key);
        for old in was {
            assets.add_rename(kind, named(old), key.clone());
        }
    }
}

/// Each entry's `id` with the keys its `was: [..]` lists, for an entry that lists
/// any: `Stat(id: "pumps:pump", was: ["pumps:old_pump"])`, in a file of one entry or
/// a list of them [X6, renamed data keys].
fn entry_renames(toks: &[ron::Token]) -> Vec<(String, Vec<String>)> {
    // An entry's own bracket: the file's one value, or an item of its list.
    let opens =
        |t: &ron::Token| t.punct('(') && (t.depth == 0 || t.depth == 1 && t.outer == Some('['));
    let mut entries: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        if opens(t) {
            entries.push((None, Vec::new()));
        } else if let Some(entry) = entries.last_mut()
            && ron::in_entry(t)
            && toks.get(i + 1).is_some_and(|c| c.punct(':'))
        {
            if t.ident("id") {
                if let Some(id) = toks.get(i + 2).and_then(ron::Token::text) {
                    entry.0 = Some(id.to_string());
                }
            } else if t.ident("was") && toks.get(i + 2).is_some_and(|b| b.punct('[')) {
                let depth = toks[i + 2].depth;
                let mut j = i + 3;
                while j < toks.len() && !(toks[j].depth == depth && toks[j].punct(']')) {
                    if toks[j].depth == depth + 1
                        && let Some(old) = toks[j].text()
                    {
                        entry.1.push(old.to_string());
                    }
                    j += 1;
                }
                i = j;
            }
        }
        i += 1;
    }
    entries
        .into_iter()
        .filter_map(|(id, was)| Some((id?, was)))
        .filter(|(_, was)| !was.is_empty())
        .collect()
}

/// A particle file's effect (`assets/**/particles/<name>.spawner.ron`, `id:
/// "game:sparks"`): what client code's `play_particles` names [items-screens-1].
pub fn add_particles_file(assets: &mut Assets, text: &str) {
    let toks = ron::tokens(text);
    if let Some(id) = first_field(&toks, "id") {
        assets.add("particles", id);
    }
}

/// What a screen's document says it is about (`subject:`), as the checker keeps it
/// beside the screen's key: `entity`, `block`, `me`, `world`, `realm`, `experience`
/// or `team` [C5; items-screens-1].
pub const SCREEN_SUBJECTS: &[&str] = &[
    "me",
    "world",
    "realm",
    "experience",
    "entity",
    "team",
    "block",
];

/// A screen file of mod `mod_id` (`ui/screens/<stem>.ui.ron`, `@<mod>:<stem>`): the
/// screen, and what it is about as `<key>#<subject>` of kind `screen_subject`
/// [C5; items-screens-1]. A document that says no subject is about the player.
pub fn add_screen_file(assets: &mut Assets, mod_id: &str, stem: &str, text: &str) {
    let key = format!("{mod_id}:{stem}");
    let toks = ron::tokens(text);
    let mut subject = "me";
    for w in toks.windows(3) {
        if w[0].ident("subject") && w[1].punct(':') {
            subject = match () {
                _ if w[2].ident("Entity") => "entity",
                _ if w[2].ident("Block") => "block",
                _ if w[2].ident("World") => "world",
                _ if w[2].ident("Realm") => "realm",
                _ if w[2].ident("Experience") => "experience",
                _ if w[2].ident("Team") => "team",
                _ => "me",
            };
            break;
        }
    }
    assets.add("screen_subject", format!("{key}#{subject}"));
    assets.add("screen", key);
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

/// After every data file is added: the engine's own memory kinds, and the
/// components every player's body carries (`player_component`), from the
/// archetype players join as.
pub fn finish(assets: &mut Assets) {
    // The engine's own memory kinds, which any brain may list [H6].
    crate::brain_defs::add_engine_kinds(assets);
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

/// The kinds of the engine's content list a mod names with `@key`, and the asset kind
/// each is. The engine's blocks are the one kind yet: `@manifold:air` in a brush
/// [rung 16; decided under the owner's delegation, 2026-11-19].
const ENGINE_KINDS: &[(&str, &str)] = &[("block", "block")];

/// The keys the engine ships with no packs loaded that a mod may name, from its
/// content list (`docs/engine-content/<crate>.ron`): each `entries` group of a kind
/// in [`ENGINE_KINDS`], as `(asset kind, key)`. A `debt` group is content the
/// engine is giving up, and is never one of them.
pub fn engine_keys(text: &str) -> Vec<(&'static str, String)> {
    let toks = ron::tokens(text);
    let mut out = Vec::new();
    // Brackets open where each token stands, counted here: 1 inside the file's
    // record, 2 inside `entries`, 3 inside a group, 4 inside its `keys`.
    let mut depth = 0usize;
    let mut in_entries = false;
    let (mut kind, mut keys): (Option<&'static str>, Vec<String>) = (None, Vec::new());
    let mut field: Option<&str> = None;
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            ron::Tok::Punct('(' | '[' | '{') => depth += 1,
            ron::Tok::Punct(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if in_entries && depth == 2 && t.punct(')') {
                    if let Some(kind) = kind.take() {
                        out.extend(keys.drain(..).map(|k| (kind, k)));
                    }
                    keys.clear();
                }
                if depth == 1 {
                    in_entries = false;
                }
            }
            ron::Tok::Ident(name)
                if depth == 1 && toks.get(i + 1).is_some_and(|n| n.punct(':')) =>
            {
                in_entries = name == "entries";
            }
            ron::Tok::Ident(name) if in_entries && depth == 3 => {
                field = Some(match name.as_str() {
                    "kind" => "kind",
                    "keys" => "keys",
                    _ => "",
                });
            }
            ron::Tok::Str(text) if in_entries && depth == 3 && field == Some("kind") => {
                kind = ENGINE_KINDS
                    .iter()
                    .find(|(k, _)| k == text)
                    .map(|(_, asset)| *asset);
            }
            ron::Tok::Str(text) if in_entries && depth == 4 && field == Some("keys") => {
                keys.push(text.clone());
            }
            _ => {}
        }
    }
    out
}

/// Add the keys the engine ships that a mod may name ([`engine_keys`]), from its
/// content list's files (a bundle's `engine_content`).
pub fn add_engine(assets: &mut Assets, content: &[(String, String)]) {
    for (_, text) in content {
        for (kind, key) in engine_keys(text) {
            assets.add(kind, key);
        }
    }
}

/// Add the sockets a model file declares (`path` relative to its mod,
/// `assets/<namespace>/models/…/<name>.model.ron`): each key of its `sockets:` map,
/// in the namespace its path names (`assets/base/models/player/default.model.ron`'s
/// `"hand_r"` is `base:hand_r`) [K6; base-lib-3]. A file outside an `assets/<ns>/`
/// folder names none.
pub fn add_model_sockets(assets: &mut Assets, path: &str, text: &str) {
    let Some(ns) = path
        .strip_prefix("assets/")
        .and_then(|rest| rest.split('/').next())
        .filter(|ns| !ns.is_empty() && !ns.ends_with(".ron"))
    else {
        return;
    };
    let toks = ron::tokens(text);
    for (i, t) in toks.iter().enumerate() {
        // `sockets: { "name": (…), … }`: the map's own keys, one bracket in.
        if !t.ident("sockets") || !toks.get(i + 1).is_some_and(|c| c.punct(':')) {
            continue;
        }
        let Some(open) = toks.get(i + 2).filter(|b| b.punct('{')) else {
            continue;
        };
        let inside = open.depth + 1;
        for w in toks[i + 3..].windows(2) {
            if w[0].depth < inside {
                break;
            }
            if w[0].depth == inside
                && w[1].punct(':')
                && let Some(name) = w[0].text()
            {
                assets.add("socket", format!("{ns}:{name}"));
            }
        }
    }
}

/// Add a mod's `assets.txt`.
pub fn add_listed(assets: &mut Assets, text: &str) {
    assets.extend(&Assets::parse(text));
}

#[cfg(test)]
mod tests {
    use super::{add_data_file, engine_keys};

    /// A pack's block traits are the traits a brush names: the declarations', never
    /// a patch's target.
    /// A model's sockets are sockets of its namespace, read from the `sockets:` map's
    /// own keys: not a nested map's, not a comment's [K6; base-lib-3].
    #[test]
    fn a_models_sockets_are_sockets() {
        let mut assets = patina_sema::Assets::default();
        super::add_model_sockets(
            &mut assets,
            "assets/base/models/player/default.model.ron",
            "(\n  overrides: { \"walk\": (x: 1) },\n  sockets: {\n    \"head\": (node: \"head\"),\n    // \"old\": gone\n    \"hand_r\": (node: \"rightItem\", meta: { \"inner\": 1 }),\n  },\n  events: [],\n)",
        );
        let got: Vec<(String, String)> = assets
            .iter()
            .map(|(k, kind)| (k.to_string(), kind.to_string()))
            .collect();
        assert_eq!(
            got,
            [
                ("base:hand_r".to_string(), "socket".to_string()),
                ("base:head".to_string(), "socket".to_string()),
            ]
        );
        // A file outside `assets/<namespace>/` names none.
        let mut none = patina_sema::Assets::default();
        super::add_model_sockets(&mut none, "assets/x.model.ron", "(sockets: { \"a\": () })");
        assert_eq!(none.iter().count(), 0);
    }

    /// X6, renamed data keys: an entry's `was` keys are renames of its key, in a
    /// file of one entry or a list, wherever the field stands in the entry; a nested
    /// record's `was` and a comment are not.
    #[test]
    fn an_entrys_was_keys_are_renames_of_its_key() {
        let mut assets = patina_sema::Assets::default();
        add_data_file(
            &mut assets,
            "data/items/pump.ron",
            "Item(id: \"pumps:pump\", was: [\"pumps:old_pump\", \"pumps:pump_v0\"], extra: (was: [\"pumps:no\"]))",
        );
        add_data_file(
            &mut assets,
            "data/sound_events/s.ron",
            "[\n  SoundEvent(was: [\"pumps:clank\"], id: \"pumps:clunk\"),\n  // was: [\"pumps:nope\"]\n  SoundEvent(id: \"pumps:hiss\"),\n]",
        );
        add_data_file(
            &mut assets,
            "data/tags/t.ron",
            "Tag(id: \"pumps:wet.very\", was: [\"pumps:damp\"])",
        );
        let got: Vec<(&str, &str, &str)> = assets.renames().collect();
        assert_eq!(
            got,
            [
                ("sound", "pumps:clank", "pumps:clunk"),
                ("item", "pumps:old_pump", "pumps:pump"),
                ("item", "pumps:pump_v0", "pumps:pump"),
                ("tag", "pumps:tag/damp", "pumps:tag/wet/very"),
            ]
        );
        assert_eq!(assets.renamed("pumps:old_pump"), Some("pumps:pump"));
        assert_eq!(
            assets.renamed_as("pumps:clank", "sound"),
            Some("pumps:clunk")
        );
        assert_eq!(assets.renamed_as("pumps:clank", "item"), None);
        // A key that is an entry is never read as an old one.
        assert_eq!(assets.renamed("pumps:pump"), None);
    }

    #[test]
    fn a_packs_block_traits_are_traits() {
        let mut assets = patina_sema::Assets::default();
        add_data_file(
            &mut assets,
            "data/block_traits/liquid.ron",
            "[Trait(id: \"base:liquid\", kind: Membership), Trait(id: \"base:hot\", kind: Bool)]",
        );
        add_data_file(
            &mut assets,
            "data/block_traits/more.update.ron",
            "[Patch(target: \"base:liquid\", ops: [Append(path: [\"members\"], value: [\"base:oil\"])])]",
        );
        let got: Vec<(String, String)> = assets
            .iter()
            .map(|(k, kind)| (k.to_string(), kind.to_string()))
            .collect();
        assert_eq!(
            got,
            [
                ("base:hot".to_string(), "trait".to_string()),
                ("base:liquid".to_string(), "trait".to_string()),
            ]
        );
    }

    /// The content list's form (docs/engine-content/README.md): `entries` of a kind a
    /// mod names are its keys; other kinds, `debt`, a `why` and comments are not.
    #[test]
    fn the_engine_s_blocks_are_read_from_its_content_list() {
        let text = r#"// "manifold:commented"
(
    entries: [
        (
            kind: "block",
            why: "The null block (keys: [\"manifold:not_a_key\"]).",
            keys: [
                "manifold:air",
                "manifold:unknown",
            ],
        ),
        (
            kind: "manifold:tag",
            why: "Not a block.",
            keys: ["manifold:some_tag"],
        ),
    ],
    debt: [
        (
            kind: "block",
            category: "W",
            rows: ["W1"],
            keys: ["manifold:leaving"],
        ),
    ],
)
"#;
        assert_eq!(
            engine_keys(text),
            [
                ("block", "manifold:air".to_string()),
                ("block", "manifold:unknown".to_string()),
            ]
        );
    }
}
