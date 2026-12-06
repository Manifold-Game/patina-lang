use super::add_use;

fn added(manifest: &str, node: &str) -> String {
    let e = add_use(manifest, node);
    let at = e.range.start as usize;
    assert_eq!(e.file.as_deref(), Some("mod.toml"));
    format!("{}{}{}", &manifest[..at], e.insert, &manifest[at..])
}

#[test]
fn a_node_goes_into_the_uses_list() {
    let m = "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"entity.others\"]\n";
    assert_eq!(
        added(m, "item.give"),
        "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"entity.others\", \"item.give\"]\n"
    );
    let m = "[permissions]\nuses = []\n";
    assert_eq!(
        added(m, "item.give"),
        "[permissions]\nuses = [\"item.give\"]\n"
    );
    let m = "[permissions]\nuses = [\n    \"a\",\n]\n";
    assert_eq!(
        added(m, "b"),
        "[permissions]\nuses = [\n    \"a\", \"b\",\n]\n"
    );
}

#[test]
fn a_section_or_a_line_is_added_when_there_is_none() {
    let m = "[package]\nid = \"m\"\n";
    assert_eq!(
        added(m, "build.state"),
        "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"build.state\"]\n"
    );
    let m = "[package]\nid = \"m\"";
    assert_eq!(
        added(m, "build.state"),
        "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"build.state\"]\n"
    );
    let m = "[permissions]\n# what it may do\n\n[runtime]\n";
    assert_eq!(
        added(m, "x.y"),
        "[permissions]\nuses = [\"x.y\"]\n# what it may do\n\n[runtime]\n"
    );
    // A `uses` in another section is not the one.
    let m = "[other]\nuses = [\"z\"]\n";
    assert_eq!(
        added(m, "x.y"),
        "[other]\nuses = [\"z\"]\n\n[permissions]\nuses = [\"x.y\"]\n"
    );
}
