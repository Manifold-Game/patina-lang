use super::*;

fn read(text: &str) -> Result<TypeSurface, String> {
    TypeSurface::from_json(&serde_json::from_str(text).expect("JSON"))
}

#[test]
fn a_type_section_reads_its_layouts_handles_clock_and_units() {
    let t = read(
        r#"{
          "reprs": {
            "thing": "entity",
            "spot": { "flat": ["f64", "f64", "f64"], "vector": true, "plain": true },
            "bag": { "flat": ["i32", "i64"], "unique": true }
          },
          "handles": { "Actor": "carrier", "Pilot": "narrowed" },
          "narrow": "toy.find_pilot",
          "aliases": { "Owner": "Actor" },
          "clock": "Clock",
          "units": { "t": "ticks" }
        }"#,
    )
    .expect("a type section");
    assert_eq!(t.reprs["thing"], ReprDecl::Core("entity".into()));
    let ReprDecl::Flat(spot) = &t.reprs["spot"] else {
        panic!("a flat layout")
    };
    assert_eq!(spot.slots, [Slot::F64; 3]);
    assert!(spot.vector && spot.plain && !spot.unique);
    assert!(
        matches!(&t.reprs["bag"], ReprDecl::Flat(b) if b.unique && b.slots == [Slot::I32, Slot::I64])
    );
    assert_eq!(t.handle("Owner"), Some(("Actor", HandleRole::Carrier)));
    assert_eq!(t.handle("Pilot"), Some(("Pilot", HandleRole::Narrowed)));
    assert_eq!(t.narrow.as_deref(), Some("toy.find_pilot"));
    assert!(t.is_built_in("Clock") && t.is_built_in("Owner") && !t.is_built_in("Spot"));
    assert!(t.is_ticks("t") && !t.is_ticks("s"));
}

#[test]
fn a_type_section_must_be_consistent() {
    for (text, says) in [
        (
            r#"{ "handles": { "A": "carrier", "B": "carrier" } }"#,
            "one `carrier`",
        ),
        (
            r#"{ "handles": { "P": "narrowed" } }"#,
            "narrows a `carrier`",
        ),
        (
            r#"{ "handles": { "A": "carrier", "P": "narrowed" } }"#,
            "go together",
        ),
        (
            r#"{ "handles": { "A": "carrier" }, "narrow": "x" }"#,
            "go together",
        ),
        (
            r#"{ "handles": { "A": "carrier" }, "aliases": { "B": "C" } }"#,
            "doesn't declare",
        ),
        (
            r#"{ "handles": { "A": "carrier" }, "clock": "A" }"#,
            "the clock's type",
        ),
        (
            r#"{ "reprs": { "v": { "flat": ["f64", "i64", "f64"], "vector": true } } }"#,
            "three slots of one kind",
        ),
        (r#"{ "reprs": { "v": { "flat": ["u8"] } } }"#, "a slot is"),
        (r#"{ "units": { "ft": "distance" } }"#, "measures `ticks`"),
    ] {
        let err = read(text).expect_err(text);
        assert!(err.contains(says), "{text}: {err}");
    }
}

#[test]
fn a_layout_may_say_how_its_values_are_kept() {
    let t = read(
        r#"{ "reprs": { "mark": {
            "flat": ["f64", "i64", "i64", "i32", "i32"],
            "kept": ["f64", "handle", "i64", "str"],
            "kept_note": "by id"
        } } }"#,
    )
    .expect("a layout kept its own way");
    let Some(ReprDecl::Flat(f)) = t.reprs.get("mark") else {
        panic!("a flat layout")
    };
    assert_eq!(
        f.kept,
        Some(vec![Kept::F64, Kept::Handle, Kept::I64, Kept::Str])
    );
    assert_eq!(f.kept_note.as_deref(), Some("by id"));
    for bad in [
        r#"{ "reprs": { "m": { "flat": ["i64", "i64"], "kept": ["i64"] } } }"#,
        r#"{ "reprs": { "m": { "flat": ["i64"], "kept": ["pointer"] } } }"#,
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_layout_may_say_how_its_values_cross_a_call() {
    let t = read(
        r#"{ "reprs": {
          "spot": { "flat": ["f64", "f64", "f64"], "wire": ["float", "float", "float"] },
          "bag": { "flat": ["i32", "i32", "i32", "i64"], "wire": ["handle", "text", "int"] },
          "plain": { "flat": ["i64"] }
        } }"#,
    )
    .expect("a type section");
    let wire = |word: &str| match &t.reprs[word] {
        ReprDecl::Flat(f) => f.wire.clone(),
        ReprDecl::Core(_) => panic!("a flat layout"),
    };
    assert_eq!(wire("spot"), Some(vec![WirePart::Float; 3]));
    assert_eq!(
        wire("bag"),
        Some(vec![WirePart::Handle, WirePart::Text, WirePart::Int])
    );
    assert_eq!(wire("plain"), None);
    for (flat, parts, says) in [
        (r#"["f64"]"#, r#"["int"]"#, "doesn't fit its slots at 0"),
        (
            r#"["i64", "i64"]"#,
            r#"["int"]"#,
            "covers 1 slots, not its 2",
        ),
        (r#"["i32"]"#, r#"["text"]"#, "doesn't fit its slots at 0"),
        (r#"["i64"]"#, r#"["zigzag"]"#, "a `wire` part is"),
    ] {
        let text = format!(r#"{{ "reprs": {{ "x": {{ "flat": {flat}, "wire": {parts} }} }} }}"#);
        let err = read(&text).expect_err(parts);
        assert!(err.contains(says), "{err}");
    }
}

#[test]
fn a_type_section_names_the_handles_that_cross() {
    let t = read(r#"{ "crossing": ["Badge", "Ticket"] }"#).expect("a type section");
    assert!(t.crossing.contains("Badge") && t.crossing.contains("Ticket"));
    assert!(read(r#"{ "crossing": "Badge" }"#).is_err());
    assert!(read(r#"{ "crossing": [3] }"#).is_err());
}

#[test]
fn a_type_section_reads_its_trait_limits_and_its_data_script_type() {
    let t = read(
        r#"{
          "handles": { "Actor": "carrier", "Pilot": "narrowed" },
          "narrow": "toy.find_pilot",
          "traits": { "Gait": { "bytes": 32 }, "Mark": {} },
          "script": { "name": "Rule", "takes": "Pilot" },
          "roles": { "place": "Spot", "cell": "Tile" },
          "type_calls": ["Deck"]
        }"#,
    )
    .expect("a type section");
    assert_eq!(t.traits["Gait"].bytes, Some(32));
    assert_eq!(t.traits["Mark"].bytes, None);
    let s = t.script.as_ref().expect("a data script type");
    assert_eq!((s.name.as_str(), s.takes.as_str()), ("Rule", "Pilot"));
    assert_eq!(t.type_for(crate::roles::TypeRole::Place), Some("Spot"));
    assert_eq!(t.type_for(crate::roles::TypeRole::Cell), Some("Tile"));
    assert_eq!(t.type_for(crate::roles::TypeRole::Area), None);
    assert!(t.type_calls.contains("Deck") && t.type_calls.len() == 1);
    // A host that declares none has neither.
    let none = read("{}").expect("an empty section");
    assert!(none.traits.is_empty() && none.script.is_none() && none.roles.is_empty());
}

#[test]
fn a_trait_limit_is_a_count_a_data_script_type_names_both_and_a_role_is_known() {
    for (text, says) in [
        (r#"{ "traits": { "Gait": { "bytes": -1 } } }"#, "is a count"),
        (
            r#"{ "traits": { "Gait": { "bytes": "64" } } }"#,
            "is a count",
        ),
        (r#"{ "script": { "name": "Rule" } }"#, "names its `takes`"),
        (r#"{ "roles": { "spot": "Spot" } }"#, "has no role `spot`"),
        (r#"{ "roles": { "place": 3 } }"#, "is not a name"),
    ] {
        let err = read(text).expect_err(text);
        assert!(err.contains(says), "{text}: {err}");
    }
}
