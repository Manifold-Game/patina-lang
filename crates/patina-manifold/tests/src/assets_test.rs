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

/// A skeleton profile's `regions:` and a model's `body_regions:` name hit regions by
/// their keys: each value with its namespace, once, and nothing else of the file (a
/// role's name, an alias's `mixamorig:Hips`, a socket) [P5; the owner's decision 6].
#[test]
fn profiles_and_models_name_hit_regions() {
    let mut assets = patina_sema::Assets::default();
    super::add_hit_regions(
        &mut assets,
        "(
  roles: [(name: \"hips\", aliases: [(family: Mixamo, names: [\"mixamorig:Hips\"])])],
  regions: [
    (\"hips\", \"base:torso\"),
    (\"head\", \"base:head\"),
    (\"neck\", \"base:head\"),
  ],
)",
    );
    super::add_hit_regions(
        &mut assets,
        "(
  body_regions: Map({
    \"head\": \"base:head\",
    \"tail\": \"mymod:tail\",
    \"leg\": \"legs\",
  }),
  sockets: { \"eyes\": (node: \"base:eyes\") },
)",
    );
    let got: Vec<(String, String)> = assets
        .iter()
        .map(|(k, kind)| (k.to_string(), kind.to_string()))
        .collect();
    assert_eq!(
        got,
        [
            ("base:head".to_string(), "hit_region".to_string()),
            ("base:torso".to_string(), "hit_region".to_string()),
            ("mymod:tail".to_string(), "hit_region".to_string()),
        ]
    );
}

/// The strings that name an archetype's components, which a renamed component's
/// keys follow into [the owner's decision, 2026-12-05]: a map's keys and a patch's
/// path step after `"components"`; never the archetype's id, a component's field
/// value or a comment.
#[test]
fn an_archetypes_component_keys_are_its_maps_keys_and_a_patchs_path() {
    let keys = |text: &str| -> Vec<String> {
        let toks = crate::ron::tokens(text);
        crate::ron::component_keys(&toks)
            .iter()
            .map(|t| t.text().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        keys(
            "Archetype(id: \"game:crow\", components: {\n  \"manifold-ai:brain\": (def: \"game:crow\"),\n  // \"game:old\": (),\n  \"game:crow\": (),\n  \"game:crow--settings\": (nest: \"game:nest\"),\n})"
        ),
        ["manifold-ai:brain", "game:crow", "game:crow--settings"]
    );
    assert_eq!(
        keys(
            "[Patch(target: \"game:crow\", ops: [\n  Remove(path: [\"components\", \"game:crow--public\"]),\n  Merge(path: [\"components\"], value: { \"game:crow\": () }),\n  Set(path: [\"tags\", \"game:x\"], value: ()),\n])]"
        ),
        ["game:crow--public", "game:crow"]
    );
}

/// The field names an archetype writes in its components' values, which a renamed
/// var follows into [the owner's decision, 2026-12-05]: a field directly in a
/// component's value (a map's, or an op's whose path ends at the component), or a
/// path's step after the component; never a field of a nested value, the
/// archetype's own, or a comment's.
#[test]
fn an_archetypes_component_fields_are_its_values_names_and_a_patchs_path() {
    let fields = |text: &str| -> Vec<(String, String)> {
        let toks = crate::ron::tokens(text);
        crate::ron::component_fields(&toks)
            .iter()
            .map(|(k, t)| {
                let name = match &t.tok {
                    crate::ron::Tok::Ident(n) => n.clone(),
                    _ => format!("\"{}\"", t.text().unwrap()),
                };
                assert_eq!(&text[t.start..t.end], name.trim_matches('"'));
                (k.to_string(), name)
            })
            .collect()
    };
    let pairs = |p: &[(&str, &str)]| -> Vec<(String, String)> {
        p.iter()
            .map(|(k, f)| (k.to_string(), f.to_string()))
            .collect()
    };
    assert_eq!(
        fields(
            "Archetype(id: \"game:sign\", persistence: Saved, components: {\n  \"manifold-sim:position\": (),\n  // \"game:sign--public\": (old: 1),\n  \"game:sign--public\": (label: \"Welcome\", at: (x: 1, y: 2), shown: Some(true)),\n  \"game:sign--settings\": (colour: \"red\"),\n})"
        ),
        pairs(&[
            ("game:sign--public", "label"),
            ("game:sign--public", "at"),
            ("game:sign--public", "shown"),
            ("game:sign--settings", "colour"),
        ])
    );
    assert_eq!(
        fields(
            "[Patch(target: \"game:sign\", ops: [\n  Set(path: [\"components\", \"game:sign--public\", \"label\"], value: \"Hi\"),\n  Set(path: [\"components\", \"game:sign\"], value: (count: 3)),\n  Merge(value: (count: 4), path: [\"components\", \"game:sign\"]),\n  Merge(path: [\"components\"], value: { \"game:sign--public\": (label: \"Yo\") }),\n  Set(path: [\"tags\", \"game:x\"], value: (label: 1)),\n  Remove(path: [\"components\", \"game:sign--owner\"]),\n])]"
        ),
        pairs(&[
            ("game:sign--public", "\"label\""),
            ("game:sign", "count"),
            ("game:sign", "count"),
            ("game:sign--public", "label"),
        ])
    );
}
