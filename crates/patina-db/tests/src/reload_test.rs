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
        conserved: Some(vec![]),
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
