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
