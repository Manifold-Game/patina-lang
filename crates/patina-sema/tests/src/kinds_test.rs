use std::hash::Hasher;

use super::*;
use crate::items::{Assets, FileItems, ItemCx, file_items};

/// A Bevy-like host's kind data: the schedule a `system` runs in.
#[derive(Clone, Debug, PartialEq)]
struct Schedule(String);

impl KindData for Schedule {
    fn shape(&self, what: &mut dyn Hasher, _places: &mut dyn Hasher) {
        what.write(self.0.as_bytes());
    }
}

fn profile() -> SurfaceProfile {
    SurfaceProfile::parse(
        r#"{ "kinds": { "system": { "class": "attached", "shape": "body" },
                        "tool": { "class": "tool", "shape": "body" } } }"#,
    )
    .expect("a profile")
}

/// The items of one `system`, read by a host with no rules of its own.
fn items() -> FileItems {
    let profile = profile();
    let (prelude, diags) = crate::prelude::read("", &profile);
    assert!(diags.is_empty(), "{diags:?}");
    let src = "system Mover {\n    var speed = 1\n}\n";
    let parse = patina_syntax::parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &prelude,
            assets: &Assets::default(),
            src,
            conserved: &[],
            file: "",
            dialect: crate::dialect::data_only(),
        },
    )
}

#[test]
fn a_kind_is_its_word_in_the_profile() {
    let p = profile();
    let system = KindId::of(&p, "system").expect("declared");
    let tool = KindId::of(&p, "tool").expect("declared");
    assert_eq!(system.class(), KindClass::Attached);
    assert_eq!(tool.class(), KindClass::Tool);
    assert_eq!(system.word(&p), Some("system"));
    assert_eq!(tool.word(&p), Some("tool"));
    assert_ne!(system, tool);
    assert_eq!(KindId::of(&p, "component"), None);
}

#[test]
fn a_unit_is_of_its_declarations_kind() {
    let items = items();
    assert!(items.diagnostics.is_empty(), "{:?}", items.diagnostics);
    let [unit] = items.components.as_slice() else {
        panic!("one unit: {:?}", items.components);
    };
    assert_eq!(unit.kind(), KindId::of(&profile(), "system"));
    assert!(unit.is_attached());
    assert!(unit.ext.is_empty());
}

#[test]
fn kind_data_is_part_of_the_items_shape() {
    // The incremental build reuses a body's check while the shape holds: a change to
    // what a host keeps on a unit must change it.
    let mut items = items();
    let plain = items.shape();
    items.components[0].ext.insert(Schedule("update".into()));
    let update = items.shape();
    assert_ne!(plain, update);
    items.components[0].ext.insert(Schedule("fixed".into()));
    let fixed = items.shape();
    assert_ne!(update, fixed);
    items.components[0].ext.insert(Schedule("update".into()));
    assert_eq!(items.shape(), update);
}

#[test]
fn a_units_data_compares_and_clones() {
    let mut a = UnitExt::default();
    a.insert(Schedule("update".into()));
    let b = a.clone();
    assert_eq!(a, b);
    a.insert(Schedule("fixed".into()));
    assert_ne!(a, b);
    assert_eq!(a.get::<Schedule>(), Some(&Schedule("fixed".into())));
    assert_ne!(a, UnitExt::default());
}
