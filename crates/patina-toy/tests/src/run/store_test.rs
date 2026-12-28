use super::*;

#[test]
fn a_store_from_before_other_types_were_kept_reads_as_whole_numbers() {
    let store = read("Counter--version = 1\nCounter.count = 41\n");
    assert_eq!(get(&store, "Counter.count"), Some(41));
    // A `saved` var of type `int` loads the number as the bytes an `int` saves.
    assert_eq!(
        load(&store, "Counter.count"),
        Some(persist::whole_number("Counter.count", 41))
    );
    assert_eq!(write(&store), "Counter--version = 1\nCounter.count = 41\n");
}

#[test]
fn a_saved_int_is_kept_as_its_number_and_any_other_value_as_its_bytes() {
    let mut store = Store::new();
    save(
        &mut store,
        "Kit.count",
        persist::whole_number("Kit.count", -7),
    );
    save(&mut store, "Kit.name", vec![0xde, 0xad, 0x00, 0x01]);
    assert_eq!(store["Kit.count"], Kept::Whole(-7));
    assert_eq!(get(&store, "Kit.name"), None);
    let text = write(&store);
    assert_eq!(text, "Kit.count = -7\nKit.name = bytes dead0001\n");
    let again = read(&text);
    assert_eq!(again, store);
    assert_eq!(load(&again, "Kit.name"), Some(vec![0xde, 0xad, 0x00, 0x01]));
}

#[test]
fn a_line_it_cannot_read_is_left_out() {
    let store = read("A.x = bytes abc\nA.y = many\nA.z = 3\nno equals\n");
    assert_eq!(store.len(), 1);
    assert_eq!(get(&store, "A.z"), Some(3));
}

#[test]
fn a_key_with_any_text_in_it_comes_back() {
    let keys = [
        "a=b",
        " a",
        "a ",
        "two\nlines",
        "\r",
        "",
        "\"q\"",
        "back\\slash=",
        "plain key",
        "\\n",
        "a\"b",
    ];
    let mut store = Store::new();
    for (i, k) in keys.iter().enumerate() {
        set(&mut store, k, i as i64);
        save(&mut store, &format!("{k}!"), vec![0xde, i as u8]);
    }
    assert_eq!(read(&write(&store)), store);
    // One a line holds as it is stays as it is.
    assert!(write(&store).contains("\nplain key = 8\n"));
    assert_eq!(read("\"never ends = 3\n\"a\" 4\n"), Store::new());
}
