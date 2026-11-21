//! Per-state looks, light and loot in a block's definition [B2; blocks E6]
//! (`specs/blocks-e6-compiler.md`). Nothing is written in a script: the definition's
//! `states` and its model's parts' `when`s switch on the properties a script is
//! typed from, and the checker reads them as it reads `settings`. Against
//! Manifold's real host bundle; without an engine it fails
//! (`review_driver_support/engine.rs`).
//!
//! - A `when` names properties of the definition and values they take (P0621), at
//!   its line in the definition.
//! - A state's `loot` names a loot table the mod knows (P0615).
//! - A definition no script is typed from is the engine's alone.

mod review_backend_support;

use review_backend_support::*;

const SCRIPT: &str = "block Glowcap {
    on use(player: Player) {
        if block.stage < 2 {
            block.stage += 1
        }
    }
}
";

/// A glowcap's definition: three properties, then `shape` and `states` as given.
fn glowcap(shape: &str, states: &str) -> String {
    format!(
        r#"Block(
    name: "game:glowcap",
    properties: [
        (name: "stage", kind: Int(min: 0, max: 2), default: 0),
        (name: "lit", kind: Bool, default: false),
        (name: "hue", kind: Enum(["blue", "green"]), default: "blue"),
    ],
    {shape}
    states: [
        {states}
    ],
    traits: {{ "manifold:usable": true }},
)"#
    )
}

const MODEL: &str = r#"shape: Model((elements: [
        (from: (0.375, 0.0, 0.375), to: (0.625, 0.5, 0.625),
         faces: {"pos_x": (texture: "game:block/stem")}),
        (from: (0.125, 0.5, 0.125), to: (0.875, 0.75, 0.875), when: (props: {"stage": "2"}),
         faces: {"pos_y": (texture: "game:block/cap")}),
    ])),"#;

const FILE: &str = "assets/blocks/glowcap.block.ron";

/// The errors of a build of the glowcap's script (when `script`) and `def`, each as
/// its code, the text it stands on and its file.
fn errors(def: &str, script: bool) -> Vec<(&'static str, String, String)> {
    let backend = backend().expect("an engine");
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    let mut a = assets();
    a.add_block(patina_manifold::block_defs::read(FILE, def).expect("a definition"));
    a.add("loot_table", "game:glowcap_ripe");
    db.set_assets(a);
    db.set_uses(vec!["build.state".into()]);
    if script {
        db.set_file("scripts/glowcap.pta", SCRIPT.to_string());
    } else {
        db.set_file("scripts/other.pta", "component Other {}\n".to_string());
    }
    db.build(MOD, &Default::default())
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            let at = def
                .get(d.range.start as usize..d.range.end as usize)
                .unwrap_or("")
                .to_string();
            (d.code, at, d.file.clone())
        })
        .collect()
}

#[test]
fn a_definitions_states_are_read_and_a_good_one_passes() {
    let states = r##"(when: (props: {"stage": "0"}), shape: Some(Model((elements: [
            (from: (0.4, 0.0, 0.4), to: (0.6, 0.1, 0.6), when: (props: {"hue": "green"}),
             faces: {"pos_y": (texture: "game:block/spore")}),
        ])))),
        (when: (props: {"lit": "true", "hue": "green"}), light_level: Some(10), light_color: Some("#40C0FF")),
        (when: (props: {"stage": "2"}), loot: Some("game:glowcap_ripe")),"##;
    let text = glowcap(MODEL, states);
    let def = patina_manifold::block_defs::read(FILE, &text).unwrap();
    // The type's model's part, then the spore's model's.
    let parts: Vec<String> = def.parts.iter().map(|w| w.words()).collect();
    assert_eq!(parts, ["stage 2", "hue green"]);
    let states: Vec<(String, String)> = def
        .states
        .iter()
        .map(|s| (s.when.words(), s.changes()))
        .collect();
    assert_eq!(
        states,
        [
            ("stage 0".into(), "its own model".into()),
            ("lit true, hue green".into(), "light 10 `#40C0FF`".into()),
            ("stage 2".into(), "loot `game:glowcap_ripe`".into()),
        ]
    );
    let (key, at) = def.states[2].loot.clone().unwrap();
    assert_eq!(key, "game:glowcap_ripe");
    assert_eq!(
        &text[at.start as usize..at.end as usize],
        "game:glowcap_ripe"
    );
    let w = &def.states[1].when;
    assert_eq!(
        &text[w.range.start as usize..w.range.end as usize],
        r#"when: (props: {"lit": "true", "hue": "green"})"#
    );
    assert_eq!(errors(&text, true), Vec::new());
}

#[test]
fn a_when_names_the_definitions_properties_and_their_values() {
    let file = FILE.to_string();
    for (states, wrong) in [
        // A property the definition doesn't declare (the closest is said).
        (
            r#"(when: (props: {"stag": "1"}), light_level: Some(4)),"#,
            "stag",
        ),
        // A value outside its range, not a bool, not a case.
        (
            r#"(when: (props: {"stage": "3"}), light_level: Some(4)),"#,
            "3",
        ),
        (
            r#"(when: (props: {"lit": "maybe"}), light_level: Some(4)),"#,
            "maybe",
        ),
        (
            r#"(when: (props: {"hue": "red"}), light_level: Some(4)),"#,
            "red",
        ),
        // A value written as a number: the engine reads strings.
        (
            r#"(when: (props: {"stage": 2}), light_level: Some(4)),"#,
            "2",
        ),
        // Nothing named: every value's belongs on the type.
        (r#"(when: (), light_level: Some(4)),"#, "when: ()"),
    ] {
        assert_eq!(
            errors(&glowcap("", states), true),
            [("P0621", wrong.to_string(), file.clone())],
            "{states}"
        );
    }
    // A part of the model, as a state.
    let model = MODEL.replace(r#"{"stage": "2"}"#, r#"{"age": "2"}"#);
    assert_eq!(
        errors(&glowcap(&model, ""), true),
        [("P0621", "age".to_string(), file.clone())]
    );
}

#[test]
fn a_states_loot_is_a_table_the_mod_knows() {
    let text = glowcap(
        "",
        r#"(when: (props: {"stage": "2"}), loot: Some("game:glowcap_rip")),"#,
    );
    assert_eq!(
        errors(&text, true),
        [("P0615", "game:glowcap_rip".to_string(), FILE.to_string())]
    );
}

#[test]
fn a_definition_no_script_is_typed_from_is_the_engines() {
    let text = glowcap(
        "",
        r#"(when: (props: {"stag": "9"}), loot: Some("game:nothing")),"#,
    );
    assert_eq!(errors(&text, false), Vec::new());
}
