use super::*;

#[test]
fn uris_and_paths_round_trip() {
    for p in ["/home/a b/mods/é/scripts/x.pta", "/tmp/100%/x#y.pta"] {
        let uri = path_to_uri(Path::new(p));
        assert!(uri.starts_with("file:///"), "{uri}");
        assert!(!uri[7..].contains(' ') && !uri.contains('#'), "{uri}");
        assert_eq!(uri_to_path(&uri).unwrap(), PathBuf::from(p));
    }
    assert_eq!(uri_to_path("untitled:Untitled-1"), None);
    // Editors may write a drive's colon either way.
    assert_eq!(
        uri_to_path("file:///home/x%3Ay.pta").unwrap(),
        PathBuf::from("/home/x:y.pta")
    );
}

#[test]
fn a_formatted_file_is_one_edit_over_what_changed() {
    let old = "a\n  b  \nc\n";
    let new = "a\n    b\nc\n";
    let edits = whole_edit(old, new, Encoding::Utf16);
    let e = &edits[0];
    // What the two share at the start (`a\n  `) and the end (`\nc\n`) stays.
    assert_eq!(e["newText"], "  b");
    assert_eq!(e["range"]["start"], json!({"line": 1, "character": 2}));
    assert_eq!(e["range"]["end"], json!({"line": 1, "character": 5}));
    // Applied, it gives the new text.
    let mut t = old.to_string();
    crate::text::apply_change(
        &mut t,
        &json!({"range": e["range"], "text": e["newText"]}),
        Encoding::Utf16,
    )
    .unwrap();
    assert_eq!(t, new);
    assert_eq!(whole_edit(old, old, Encoding::Utf16), json!([]));
    // Shared characters at both ends that overlap are counted once.
    let edits = whole_edit("aa", "aaa", Encoding::Utf16);
    let mut t = "aa".to_string();
    crate::text::apply_change(
        &mut t,
        &json!({"range": edits[0]["range"], "text": edits[0]["newText"]}),
        Encoding::Utf16,
    )
    .unwrap();
    assert_eq!(t, "aaa");
}
