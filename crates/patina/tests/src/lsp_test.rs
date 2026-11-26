use super::*;

#[test]
fn a_kept_file_is_written_once_and_read_only() {
    let dir = std::env::temp_dir().join(format!("patina-keep-test-{}", std::process::id()));
    let p = keep_file(&dir, "manifold.pta", "host type Item: asset(item)\n").unwrap();
    assert_eq!(
        std::fs::read_to_string(&p).unwrap(),
        "host type Item: asset(item)\n"
    );
    assert!(std::fs::metadata(&p).unwrap().permissions().readonly());
    assert_eq!(
        keep_file(&dir, "manifold.pta", "host type Item: asset(item)\n"),
        Some(p.clone())
    );
    let other = keep_file(&dir, "manifold.pta", "host type Sound: asset(sound)\n").unwrap();
    assert_ne!(other, p);
    // Read-only files are removed by making their folder's files writable first.
    for f in [&p, &other] {
        let mut perms = std::fs::metadata(f).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(f, perms).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_mod_toml_says_its_version() {
    let t = "[package]\nid = \"a\"\nversion = \"0.3.1\"\n[deps]\nversion = \"9\"\n";
    assert_eq!(version_of_mod_toml(t).as_deref(), Some("0.3.1"));
    assert_eq!(version_of_mod_toml("[deps]\nversion = \"1\"\n"), None);
}

#[test]
fn the_overlay_answers_open_files_and_lists_unsaved_ones() {
    let o = Overlay::default();
    let dir = std::env::temp_dir();
    let p = dir.join("patina-lsp-overlay-test-unsaved.pta");
    assert!(o.stamp(&p).is_none());
    o.set(&p, Some("component A {}".into()));
    assert_eq!(o.read(&p).unwrap(), b"component A {}");
    assert!(
        o.list(&dir)
            .iter()
            .any(|(n, d)| n == "patina-lsp-overlay-test-unsaved.pta" && !d)
    );
    let first = o.stamp(&p).unwrap();
    o.set(&p, Some("component B {}".into()));
    assert_ne!(o.stamp(&p).unwrap(), first, "an edit is a change");
    assert!(o.write(&p, b"x").is_err());
    o.set(&p, None);
    assert!(o.stamp(&p).is_none());
}
