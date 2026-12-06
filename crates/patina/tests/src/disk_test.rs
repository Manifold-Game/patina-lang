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

#[test]
fn a_write_that_fails_leaves_no_temporary_file_and_the_target_as_it_was() {
    let dir = std::env::temp_dir().join(format!("patina-write-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("a.component.wasm");
    write_atomic(&file, b"one").unwrap();
    write_atomic(&file, b"two").unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"two");
    // A folder stands where the file should go: the rename fails.
    let taken = dir.join("b.component.wasm");
    std::fs::create_dir_all(taken.join("inside")).unwrap();
    let e = write_atomic(&taken, b"three").unwrap_err();
    assert!(e.contains("b.component.wasm"), "{e}");
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.iter().all(|n| !n.ends_with(".patina-tmp")), "{left:?}");
    assert!(taken.join("inside").is_dir());
    // The temporary file is this process's own, and still ends as mods ignore it.
    let tmp = temp_path(&file);
    let name = tmp.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        name,
        format!("a.component.wasm.{}.patina-tmp", std::process::id())
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
