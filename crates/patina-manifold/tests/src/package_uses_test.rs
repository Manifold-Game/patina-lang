#[test]
fn uses_are_read_from_permissions() {
    let toml = "[package]\nid = \"m\"\n\n# what it does\n[permissions]\nuses = [\"gameplay.presentation\", \"entity.others\"]\n\n[runtime]\nmemory = \"scratch\"\n";
    assert_eq!(
        super::uses_of_mod_toml(toml),
        vec!["gameplay.presentation", "entity.others"]
    );
    let multi = "[permissions]\nuses = [\n    \"a.b\",\n    \"c.d\",\n]\n";
    assert_eq!(super::uses_of_mod_toml(multi), vec!["a.b", "c.d"]);
    assert!(super::uses_of_mod_toml("[package]\nid = \"m\"\n").is_empty());
}
