use super::*;

fn float_record(ty: Ty, v: f64) -> Vec<u8> {
    record("x", carry::key(&ty.to_string()), &v.to_le_bytes())
}

#[test]
fn a_whole_number_round_trips_and_names_the_var_its_key_names() {
    for v in [0, 1, -1, 41, i64::MAX, i64::MIN] {
        let bytes = whole_number("Counter.count", v);
        assert_eq!(whole_number_of(&bytes), Some(v));
        assert_eq!(describe(&bytes), v.to_string());
    }
    // The record is named as the var is, without its unit.
    assert_eq!(
        whole_number("Counter.count", 3),
        record("count", int_type(), &[6])
    );
    // A unit's version is kept under `--version`.
    assert_eq!(
        whole_number("Counter--version", 2),
        record(state::VERSION_RECORD, int_type(), &[4])
    );
}

#[test]
fn a_value_of_another_type_is_no_whole_number_and_is_described_as_it_is() {
    let ratio = float_record(Ty::Float, 0.1 + 0.2);
    assert_eq!(whole_number_of(&ratio), None);
    assert_eq!(describe(&ratio), "0.30000000000000004");
    assert_eq!(describe(&float_record(Ty::Distance, 1.75)), "1.75 m");
    assert_eq!(describe(&float_record(Ty::Time, 1.5)), "1.5 s");
    assert_eq!(describe(&record("lit", carry::key("bool"), &[1])), "true");
    assert_eq!(
        describe(&record(
            "name",
            carry::key("string"),
            &[3, b'A', b'd', b'a']
        )),
        "\"Ada\""
    );
    assert_eq!(describe(&record("best", carry::key("int?"), &[0])), "none");
    assert_eq!(
        describe(&record("best", carry::key("int?"), &[1, 84])),
        "42"
    );
    assert_eq!(describe(&[1, 2, 3]), "<3 bytes>");
}

#[test]
fn bytes_that_are_not_one_record_hold_no_value() {
    let mut bytes = whole_number("A.x", 5);
    assert!(value_of(&bytes).is_some());
    bytes.push(0);
    assert_eq!(value_of(&bytes), None);
    assert_eq!(value_of(&[0; 4]), None);
}
