use super::*;

#[test]
fn kinds_convert_as_the_engine_converts_them() {
    use Conversion::{Same, Widen};
    assert_eq!(conversion("I64", "I64"), Some(Same));
    assert_eq!(conversion("F64", "F64"), Some(Same));
    assert_eq!(conversion("I64", "F64"), Some(Widen));
    assert_eq!(conversion("U64", "F64"), Some(Widen));
    assert_eq!(conversion("F64", "I64"), None);
    assert_eq!(conversion("I64", "U64"), None);
    assert_eq!(conversion("I64", "String"), None);
    assert_eq!(conversion("I64", "Option(I64)"), Some(Widen));
    assert_eq!(conversion("I64", "Option(F64)"), Some(Widen));
    assert_eq!(conversion("Option(I64)", "I64"), None);
    assert_eq!(conversion("Option(I64)", "Option(F64)"), Some(Widen));
    assert_eq!(conversion("Enum(a|b)", "Enum(b|a|c)"), Some(Same));
    assert_eq!(conversion("Enum(a|b)", "Option(Enum(a|b))"), Some(Widen));
    assert_eq!(conversion("Enum(a|b)", "I64"), None);
    assert_eq!(
        conversion("Record(x:I64)", "Record(x:I64|y:F64)"),
        Some(Same)
    );
    assert_eq!(conversion("Record(x:I64)", "Enum(x)"), None);
    assert_eq!(
        conversion("AssetRef(manifold:item)", "AssetRef(manifold:item)"),
        Some(Same)
    );
    assert_eq!(
        conversion("AssetRef(manifold:item)", "AssetRef(manifold:tag)"),
        None
    );
}

#[test]
fn a_shape_reads_back_from_its_text() {
    let field = |name: &str, ty: &str, kind: Option<&str>| FieldShape {
        name: name.into(),
        ty: ty.into(),
        kind: kind.map(str::to_string),
        holds: None,
        cells: None,
    };
    let mut shape = ReloadShape {
        uses: Some(vec!["gameplay.presentation".into(), "entity.others".into()]),
        amounts: Some(vec![]),
        offers: vec![],
        ..Default::default()
    };
    shape.components.insert(
        "door_log".into(),
        ("DoorLog".into(), "scripts/my door log.pta".into()),
    );
    shape.parts.insert(
        "door_log".into(),
        PartShape {
            fields: vec![],
            replicated: Some(false),
            ..Default::default()
        },
    );
    shape.parts.insert(
        "door_log--public".into(),
        PartShape {
            fields: vec![
                field("openings", "int", Some("I64")),
                field("phase", "Phase?", Some("Option(Enum(a|b))")),
                field("old", "time", None),
            ],
            replicated: Some(true),
            version: Some(3),
            draft: true,
        },
    );
    let text = shape.to_text();
    assert_eq!(
        text,
        "patina-reload-shape 2\nuses gameplay.presentation entity.others\namounts \ncomponent door_log DoorLog scripts/my door log.pta\npart door_log server ?\npart door_log--public replicated 3 draft\nfield openings int I64\nfield phase Phase? Option(Enum(a|b))\nfield old time ?\n"
    );
    assert_eq!(ReloadShape::from_text(&text), Some(shape.clone()));
    // Format 1, from before D09, gives no versions.
    let one = text
        .replace("patina-reload-shape 2", "patina-reload-shape 1")
        .replace(" server ?", " server")
        .replace(" replicated 3 draft", " replicated");
    let mut unversioned = shape;
    for part in unversioned.parts.values_mut() {
        part.version = None;
        part.draft = false;
    }
    assert_eq!(ReloadShape::from_text(&one), Some(unversioned));
    assert_eq!(
        ReloadShape::from_text("patina-reload-shape 2\npart a server 1 drafted\n"),
        None
    );
    // Permissions not known are not "none".
    let unknown = ReloadShape::default();
    assert_eq!(ReloadShape::from_text(&unknown.to_text()), Some(unknown));
    assert_eq!(ReloadShape::from_text("patina-reload-shape 3\n"), None);
    assert_eq!(
        ReloadShape::from_text("patina-reload-shape 1\nwhat\n"),
        None
    );
}

/// What a var holds, and the cells of their own it keeps that in (D11): the
/// cells are written only when there are some, so a shape with no struct
/// holding more than one is the text it always was.
#[test]
fn a_shape_says_which_cells_a_var_keeps_its_items_in() {
    let holding = |name: &str, cells: &[&str]| FieldShape {
        name: name.into(),
        ty: "[int:Sale]".into(),
        kind: Some("List(Record(key:I64|value:U64))".into()),
        holds: Some("items".into()),
        cells: Some(cells.iter().map(|c| c.to_string()).collect()),
    };
    let mut shape = ReloadShape::default();
    shape.parts.insert(
        "house".into(),
        PartShape {
            fields: vec![holding("lots", &[]), holding("sales", &["price", "item"])],
            replicated: Some(false),
            version: Some(1),
            draft: false,
        },
    );
    let text = shape.to_text();
    assert_eq!(
        text,
        "patina-reload-shape 2\npart house server 1\nfield lots [int:Sale] List(Record(key:I64|value:U64)) items\nfield sales [int:Sale] List(Record(key:I64|value:U64)) items @price,item\n"
    );
    assert_eq!(ReloadShape::from_text(&text), Some(shape));
    let named = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    assert_eq!(
        lost_cells(
            "sales",
            &named(&["price", "item", "extra"]),
            &named(&["price", "item"])
        ),
        ["sales/<key>/extra"]
    );
    assert_eq!(
        lost_cells("lots", &[], &named(&["item", "bonus"])),
        ["lots/<key>"]
    );
    assert_eq!(
        lost_cells("sales", &named(&["price", "item"]), &[]),
        ["sales/<key>/price", "sales/<key>/item"]
    );
    assert!(
        lost_cells(
            "sales",
            &named(&["price", "item"]),
            &named(&["price", "item", "gift"])
        )
        .is_empty()
    );
}

/// Names for a shape with no type of the host's in it.
struct Plain;
impl patina_sema::Names for Plain {
    fn host_type_name(&self, _: u16) -> String {
        "?".into()
    }
    fn enum_name(&self, _: u16) -> String {
        "?".into()
    }
    fn component_name(&self, _: u16) -> String {
        "?".into()
    }
    fn amount_name(&self, _: u16) -> String {
        "?".into()
    }
}

/// The block `Bloom`'s components, its timers written as `timers`.
fn bloom(timers: &str, grow_time: &str) -> Vec<ComponentSig> {
    use patina_sema::blocks::{BlockDef, PropDef, PropKind};
    let src = format!(
        "block Bloom {{
    let grow_time = {grow_time}
{timers}}}
"
    );
    let mut assets = patina_sema::Assets::default();
    assets.add_block(BlockDef {
        key: "t:bloom".into(),
        file: "bloom.ron".into(),
        key_range: Default::default(),
        properties: vec![PropDef {
            name: "stage".into(),
            kind: PropKind::Int { min: 0, max: 4 },
            default: "0".into(),
            range: Default::default(),
        }],
        add_at: None,
        has_properties: true,
        needs_comma: false,
        settings: vec![],
        traits: vec![],
        states: vec![],
        parts: vec![],
    });
    let t = manifold_front().typed(&src, &assets);
    let errors: Vec<_> = t.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    t.components
}

/// Each component's saved parts, as Manifold's backend gives a component's.
fn saved(components: &[ComponentSig]) -> Vec<Vec<patina_backend::SavedPart>> {
    components
        .iter()
        .map(|c| {
            patina_manifold::decls::parts(c)
                .into_iter()
                .map(|p| patina_backend::SavedPart {
                    local_id: p.local_id,
                    settings: p.settings,
                    members: p.vars,
                })
                .collect()
        })
        .collect()
}

fn shape(components: &[ComponentSig]) -> ReloadShape {
    ReloadShape::of(
        components,
        &saved(components),
        &Plain,
        &[],
        &[],
        &BTreeMap::new(),
        &[],
        &[],
        &BTreeMap::new(),
        &[],
    )
}

#[test]
fn a_block_timer_is_kept_until_a_restart() {
    let both = "    on every ~grow_time {
        return
    }
    on every 2s {
        return
    }
";
    let before = shape(&bloom(both, "8min"));
    assert_eq!(
        before
            .block_timers
            .get("Bloom.every ~grow_time")
            .map(String::as_str),
        Some("memoryless:grow_time*1@480")
    );
    // The forms go with the component and read back.
    assert_eq!(
        ReloadShape::from_text(&before.to_text()),
        Some(before.clone())
    );
    // The same code: nothing to say.
    let same = bloom(both, "8min");
    assert!(
        check(
            &before,
            &shape(&same),
            &same,
            &saved(&same),
            &Plain,
            &[],
            &BTreeMap::new(),
            Live::default()
        )
        .diagnostics
        .is_empty()
    );
    // The setting's default changed, and the exact timer went: the engine keeps
    // both as they were until a restart (E10).
    let one = "    on every ~grow_time {
        return
    }
";
    let after = bloom(one, "10min");
    let said = check(
        &before,
        &shape(&after),
        &after,
        &saved(&after),
        &Plain,
        &[],
        &BTreeMap::new(),
        Live::default(),
    );
    // The engine takes the code: these wait for a start, and the reload is not
    // refused.
    assert!(!said.refused);
    let messages: Vec<&str> = said
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "this edit needs a restart: `Bloom.every 2s` goes on running: the engine takes a block's timers when the mod loads, and keeps them",
            "this edit needs a restart: `Bloom.every ~grow_time` runs as it did: the engine takes a block's timers when the mod loads",
        ],
        "{said:#?}"
    );
    assert!(
        said.diagnostics
            .iter()
            .all(|d| d.code == "P0970" && d.file == "scripts/t.pta")
    );
}

/// The components of a script that declares them as `src`.
fn typed(src: &str) -> Vec<ComponentSig> {
    let t = manifold_front().typed(src, &patina_sema::Assets::default());
    let errors: Vec<_> = t.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    t.components
}

#[test]
fn an_engine_that_adds_components_is_not_said_to_need_a_restart_for_one() {
    let before = shape(&typed(
        "component Pot {
    var soil = 0
}
",
    ));
    // A first synced var (a new part, `pot--public`) and a new component.
    let after = typed(
        "component Pot {
    var soil = 0
    sync var bloom = 0
}

component Lid {
    var shut = false
}
",
    );
    let older = check(
        &before,
        &shape(&after),
        &after,
        &saved(&after),
        &Plain,
        &[],
        &BTreeMap::new(),
        Live::default(),
    );
    assert!(older.refused);
    let messages: Vec<&str> = older
        .diagnostics
        .iter()
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "this edit needs a restart: `bloom` is `Pot`'s first var for this audience, which adds a part (`pot--public`) to the component",
            "this edit needs a restart: `Lid` is a new component, and the engine adds components only at a start",
        ],
        "{older:#?}"
    );
    let live = Live {
        adds_components: true,
        ..Live::default()
    };
    let said = check(
        &before,
        &shape(&after),
        &after,
        &saved(&after),
        &Plain,
        &[],
        &BTreeMap::new(),
        live,
    );
    assert!(!said.refused);
    assert!(said.diagnostics.is_empty(), "{said:#?}");
}

#[test]
fn an_engine_that_reapproves_uses_is_not_said_to_need_a_restart_for_them() {
    let pot = typed(
        "component Pot {
    var soil = 0
}
",
    );
    let mut before = shape(&pot);
    before.uses = Some(vec!["entity.others".into()]);
    let mut after = shape(&pot);
    after.uses = Some(vec![]);
    let older = check(
        &before,
        &after,
        &pot,
        &saved(&pot),
        &Plain,
        &[],
        &BTreeMap::new(),
        Live::default(),
    );
    assert!(older.refused);
    assert_eq!(
        older
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect::<Vec<_>>(),
        [
            "this edit needs a restart: the mod's permissions (`[permissions] uses` in mod.toml) changed"
        ]
    );
    let live = Live {
        reapproves_uses: true,
        ..Live::default()
    };
    let said = check(
        &before,
        &after,
        &pot,
        &saved(&pot),
        &Plain,
        &[],
        &BTreeMap::new(),
        live,
    );
    assert!(!said.refused);
    assert!(said.diagnostics.is_empty(), "{said:#?}");
}

#[test]
fn an_engines_flags_say_what_it_takes_live() {
    let mut features = BTreeMap::new();
    assert_eq!(Live::of(&features), Live::default());
    features.insert(Live::ADDS_COMPONENTS.to_string(), true);
    features.insert(Live::REAPPROVES_USES.to_string(), false);
    assert_eq!(
        Live::of(&features),
        Live {
            adds_components: true,
            reapproves_uses: false
        }
    );
}

/// The interpreter's front end over Manifold's prelude with no host's fail codes
/// (`Fail`'s one case `other`).
fn manifold_front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}
