use super::*;

#[test]
fn kinds_convert_as_the_host_converts_them() {
    use Conversion::{Same, Widen};
    let conversion = |old: &str, new: &str| conversion(old, new, HostKinds::default());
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
    // A host's words play no role unless its profile gives them one.
    assert_eq!(conversion("Actor", "Actor"), None);
    assert_eq!(conversion("Asset(toy:sound)", "Asset(toy:sound)"), None);
}

/// A host's handle and asset kinds convert by the roles its profile's `saved_kinds`
/// gives them, in any word (stage 25).
#[test]
fn a_hosts_saved_kinds_convert_by_their_roles() {
    use Conversion::{Same, Widen};
    let host = HostKinds {
        handle: Some("Actor"),
        asset: Some("Asset"),
    };
    let conversion = |old: &str, new: &str| conversion(old, new, host);
    assert_eq!(conversion("Actor", "Actor"), Some(Same));
    assert_eq!(conversion("Actor", "Option(Actor)"), Some(Widen));
    assert_eq!(conversion("List(Actor)", "List(Actor)"), Some(Same));
    assert_eq!(conversion("Actor", "I64"), None);
    assert_eq!(
        conversion("Asset(toy:sound)", "Asset(toy:sound)"),
        Some(Same)
    );
    assert_eq!(conversion("Asset(toy:sound)", "Asset(toy:tune)"), None);
    assert_eq!(
        conversion("AssetRef(toy:sound)", "AssetRef(toy:sound)"),
        None
    );
    let mut surface = patina_sema::surface::SurfaceProfile::default();
    surface.saved_kinds.insert("handle".into(), "Actor".into());
    surface.saved_kinds.insert("asset".into(), "Asset".into());
    assert_eq!(HostKinds::of(&surface), host);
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
    shape.units.insert(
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
        "patina-reload-shape 3\nuses gameplay.presentation entity.others\nconserved \nunit door_log DoorLog scripts/my door log.pta\npart door_log authority ?\npart door_log--public replicated 3 draft\nfield openings int I64\nfield phase Phase? Option(Enum(a|b))\nfield old time ?\n"
    );
    assert_eq!(ReloadShape::from_text(&text), Some(shape));
    assert_eq!(
        ReloadShape::from_text("patina-reload-shape 3\npart a authority 1 drafted\n"),
        None
    );
    // Permissions not known are not "none".
    let unknown = ReloadShape::default();
    assert_eq!(ReloadShape::from_text(&unknown.to_text()), Some(unknown));
    // Only this format is read: an older one, or a newer, is no shape.
    assert_eq!(ReloadShape::from_text("patina-reload-shape 2\n"), None);
    assert_eq!(ReloadShape::from_text("patina-reload-shape 4\n"), None);
    assert_eq!(
        ReloadShape::from_text("patina-reload-shape 3\nwhat\n"),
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
        holds: Some("pieces".into()),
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
        "patina-reload-shape 3\npart house authority 1\nfield lots [int:Sale] List(Record(key:I64|value:U64)) pieces\nfield sales [int:Sale] List(Record(key:I64|value:U64)) pieces @price,item\n"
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
    features.insert(Live::ADDS_UNITS.to_string(), true);
    features.insert(Live::REAPPROVES_USES.to_string(), false);
    assert_eq!(
        Live::of(&features),
        Live {
            adds_units: true,
            reapproves_uses: false
        }
    );
}
