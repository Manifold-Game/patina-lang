use super::*;

const NIGHTBLOOM: &str = include_str!("../../../../examples/scripts/06-crops/nightbloom.block.ron");

#[test]
fn the_examples_definition_is_read() {
    let d = read("nightbloom.block.ron", NIGHTBLOOM).unwrap();
    assert_eq!(d.key, "game:nightbloom");
    assert_eq!(d.local_name(), "nightbloom");
    assert_eq!(
        &NIGHTBLOOM[d.key_range.start as usize..d.key_range.end as usize],
        "game:nightbloom"
    );
    assert_eq!(d.properties.len(), 1);
    let p = &d.properties[0];
    assert_eq!(p.name, "stage");
    assert_eq!(p.kind, PropKind::Int { min: 0, max: 4 });
    assert_eq!(p.default, "0");
    assert_eq!(
        &NIGHTBLOOM[p.range.start as usize..p.range.end as usize],
        "(name: \"stage\", kind: Int(min: 0, max: 4), default: 0)"
    );
    // A new property goes after the last one's comma.
    let at = d.add_at.unwrap() as usize;
    assert!(
        NIGHTBLOOM[..at].ends_with("default: 0),"),
        "{}",
        &NIGHTBLOOM[..at]
    );
    assert!(d.has_properties && !d.needs_comma);
    assert!(d.settings.is_empty() && d.traits.is_empty());
    // Its looks, light and loot per stage [blocks E6]: a cross of its own at each
    // stage but 0, and at 4 light and a loot table. A cross has no parts.
    let states: Vec<(String, String)> = d
        .states
        .iter()
        .map(|s| (s.when.words(), s.changes()))
        .collect();
    assert_eq!(states.len(), 4);
    assert_eq!(
        states[3],
        (
            "stage 4".into(),
            "light 7 `#9DB8FF`, its own model, loot `game:nightbloom_ripe`".into()
        )
    );
    assert!(d.parts.is_empty());
}

#[test]
fn states_and_parts_are_read_where_they_are_written() {
    let text = r#"Block(
    name: "m:crop",
    properties: [(name: "age", kind: Int(min: 0, max: 2), default: 0)],
    shape: Model((elements: [
        (from: (0.0, 0.0, 0.0), to: (1.0, 0.25, 1.0), faces: {"pos_y": (texture: "m:soil")}),
        (from: (0.25, 0.25, 0.25), to: (0.75, 1.0, 0.75), when: (props: {"age": 2}),
         faces: {"pos_x": (texture: "m:ripe")}),
    ])),
    states: [
        (when: (props: {"age": "0", "wet": "true"}), textures: None, light_level: Some(3)),
        (when: (), shape: Some(Model((elements: [
            (from: (0.0, 0.0, 0.0), to: (1.0, 0.5, 1.0), when: (props: {"age": "1"}),
             faces: {"pos_y": (texture: "m:seed")}),
        ])))),
        (light_level: Some(9)),
    ],
    textures: All("m:soil"),
)"#;
    let d = read("crop.ron", text).unwrap();
    let at = |r: TextRange| &text[r.start as usize..r.end as usize];
    // The type's model's part, its value written as a number; then the state's.
    assert_eq!(d.parts.len(), 2);
    let p = &d.parts[0].props[0];
    assert_eq!(
        (p.name.as_str(), p.value.as_deref(), p.written.as_str()),
        ("age", None, "2")
    );
    assert_eq!((at(p.name_range), at(p.value_range)), ("age", "2"));
    assert_eq!(d.parts[1].words(), "age 1");
    // A state with no `when` is the engine's to refuse: not read.
    assert_eq!(d.states.len(), 2);
    let s = &d.states[0];
    assert_eq!(s.when.words(), "age 0, wet true");
    assert_eq!(at(s.when.props[1].value_range), "true");
    assert_eq!(
        (s.light_level.as_deref(), s.textures, s.shape),
        (Some("3"), false, false)
    );
    assert!(d.states[1].when.props.is_empty());
    assert_eq!(at(d.states[1].when.range), "when: ()");
    assert!(d.states[1].shape);
}

#[test]
fn every_kind_settings_and_traits() {
    let text = r#"Block(
    name: "m:lamp",
    textures: All("m:lamp"),
    properties: [
        (name: "lit", kind: Bool, default: false),
        (name: "level", kind: Int(min: -2, max: 1_000), default: "3"),
        (name: "colour", kind: Enum(["red", "green"]), default: "red")
    ],
    settings: { "grow_time": 480.0, "petal": "m:petal", "loud": true },
    traits: { "manifold:usable": true, "m:hot": 2.0 },
)"#;
    let d = read("assets/blocks/lamp.ron", text).unwrap();
    let kinds: Vec<&PropKind> = d.properties.iter().map(|p| &p.kind).collect();
    assert_eq!(
        kinds,
        [
            &PropKind::Bool,
            &PropKind::Int { min: -2, max: 1000 },
            &PropKind::Enum(vec!["red".into(), "green".into()])
        ]
    );
    assert_eq!(d.properties[1].default, "\"3\"");
    // No comma after the last entry: the fix adds one.
    let at = d.add_at.unwrap() as usize;
    assert!(text[..at].ends_with("default: \"red\")"));
    assert!(d.needs_comma);
    let settings: Vec<(&str, &str)> = d
        .settings
        .iter()
        .map(|s| (s.name.as_str(), s.value.as_str()))
        .collect();
    assert_eq!(
        settings,
        [
            ("grow_time", "480.0"),
            ("petal", "\"m:petal\""),
            ("loud", "true")
        ]
    );
    let s = &d.settings[1];
    assert_eq!(
        &text[s.value_range.start as usize..s.value_range.end as usize],
        "\"m:petal\""
    );
    assert_eq!(d.traits, ["manifold:usable", "m:hot"]);
    assert_eq!(d.file_name(), "lamp.ron");
}

#[test]
fn a_definition_with_no_properties_gets_a_list_before_its_end() {
    let text = "Block(\n    name: \"m:rock\",\n    textures: All(\"m:rock\"),\n)\n";
    let d = read("rock.ron", text).unwrap();
    assert!(!d.has_properties && d.properties.is_empty());
    assert_eq!(&text[d.add_at.unwrap() as usize..], ")\n");
    assert!(!d.needs_comma);
    let bare = read("rock.ron", "Block(name: \"m:rock\")").unwrap();
    assert!(bare.needs_comma);
}

#[test]
fn what_names_no_block_is_none() {
    assert!(read("x.ron", "ItemKind(id: \"m:x\")").is_none());
    assert!(read("x.ron", "").is_none());
}

#[test]
fn the_declared_list_is_under_assets() {
    assert_eq!(
        declared("[\"blocks/stone.ron\", \"blocks/grass.ron\"]\n"),
        ["assets/blocks/stone.ron", "assets/blocks/grass.ron"]
    );
}
