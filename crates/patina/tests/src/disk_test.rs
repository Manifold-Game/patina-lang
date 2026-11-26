use super::*;

#[test]
fn a_walk_is_in_path_order_whatever_the_disk_lists_first() {
    let disk = MemDisk::new();
    for p in [
        "m/data/b/x.ron",
        "m/data/a.ron",
        "m/data/a/z.ron",
        "m/data/B.ron",
        "m/data/a/note.txt",
    ] {
        disk.put(p, "");
    }
    let reads = Reads::new(&disk);
    let found: Vec<String> = reads
        .walk(Path::new("m/data"), ".ron")
        .iter()
        .map(|p| slashed(p))
        .collect();
    assert_eq!(
        found,
        [
            "m/data/B.ron",
            "m/data/a.ron",
            "m/data/a/z.ron",
            "m/data/b/x.ron"
        ]
    );
}

#[test]
fn what_was_read_shows_as_changed_when_it_changes() {
    let disk = MemDisk::new();
    disk.put("m/scripts/a.pta", "one");
    let reads = Reads::new(&disk);
    reads.walk(Path::new("m/scripts"), ".pta");
    assert!(matches!(reads.text(Path::new("m/scripts/a.pta")), Ok(Text::Utf8(t)) if t == "one"));
    assert!(matches!(
        reads.text(Path::new("m/assets.txt")),
        Ok(Text::Missing)
    ));
    let record = reads.into_record();
    assert_eq!(look_again(&disk, &record), record);
    // An edit, a new file in a listed folder, a file that was looked for.
    disk.put("m/scripts/a.pta", "two");
    assert_ne!(look_again(&disk, &record), record);
    disk.put("m/scripts/a.pta", "one");
    let record = look_again(&disk, &record);
    disk.put("m/scripts/b.pta", "");
    assert_ne!(look_again(&disk, &record), record);
    let record = look_again(&disk, &record);
    disk.put("m/assets.txt", "item a:b");
    assert_ne!(look_again(&disk, &record), record);
}

#[test]
fn text_that_is_not_utf8_says_where() {
    let disk = MemDisk::new();
    disk.put("a.pta", b"ok\n\xff rest");
    let reads = Reads::new(&disk);
    match reads.text(Path::new("a.pta")) {
        Ok(Text::NotUtf8 { valid, at }) => assert_eq!((valid.as_str(), at), ("ok\n", 3)),
        _ => panic!("not UTF-8"),
    }
}
