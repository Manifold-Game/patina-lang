use super::{first_key, is_brain_file, mods_of, sketched_mods};

#[test]
fn a_brain_files_mistake_is_matched_by_its_first_key() {
    assert!(is_brain_file("magpie.brain.ron"));
    assert!(is_brain_file("magpie.memories.ron"));
    assert!(!is_brain_file("nightbloom.block.ron"));
    let brain = "// a brain
Brain(id: \"game:magpie\", memories: [])
StateTree(id: \"game:t\", root: State(name: \"s\"))";
    assert_eq!(
        first_key("m.brain.ron", brain).as_deref(),
        Some("game:magpie")
    );
    let tree_first = "[StateTree(id: \"game:t\", root: State(name: \"s\")), Brain(id: \"game:b\")]";
    assert_eq!(
        first_key("m.brain.ron", tree_first).as_deref(),
        Some("game:t")
    );
    assert_eq!(first_key("q.ron", "Chapter(title: \"x\")"), None);
}

/// The sketchbook's `mod.toml` for a folder of several mods: one after another.
const SKETCH: &str = "# frostcraft/mod.toml
[mod]
id = \"frostcraft\"
version = \"1.4.0\"

[dependencies]
base = \"0.3\"              # Freezable lives here
# no beltworks: Frostcraft has never heard of it

# beltworks/mod.toml
[mod]
id = \"beltworks\"
version = \"2.1.0\"

[dependencies]
base = \"0.3\"
";

fn names(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn a_mod_toml_names_its_mods_and_what_each_depends_on() {
    assert_eq!(
        sketched_mods(SKETCH),
        [
            ("frostcraft".to_string(), vec!["base".to_string()]),
            ("beltworks".to_string(), vec!["base".to_string()]),
        ]
    );
    // A manifest of the build's own kind names no `[mod]`: one mod, as before.
    assert_eq!(sketched_mods("[package]\nid = \"door\"\n"), []);
}

#[test]
fn a_script_belongs_to_the_mod_its_name_says_or_to_the_first() {
    let scripts = names(&[
        "base__freezable.pta",
        "beltworks__conveyor.pta",
        "frost_nova.pta",
    ]);
    // The base library is in no `[mod]`: it depends on nothing, and is built
    // before the mods that list it.
    assert_eq!(
        mods_of(Some(SKETCH), &scripts),
        [
            ("base".to_string(), vec![], vec![0]),
            ("frostcraft".to_string(), vec!["base".to_string()], vec![2]),
            ("beltworks".to_string(), vec!["base".to_string()], vec![1]),
        ]
    );
    // No `mod.toml`, or one that sketches no mod: the folder is one mod.
    for toml in [None, Some("[package]\nid = \"door\"\n")] {
        assert_eq!(
            mods_of(toml, &scripts),
            [("ladder".to_string(), vec![], vec![0, 1, 2])]
        );
    }
    // Mods that list each other are still each built, once.
    let ring = "[mod]\nid = \"a\"\n[dependencies]\nb = \"1\"\n[mod]\nid = \"b\"\n[dependencies]\na = \"1\"\n";
    let built = mods_of(Some(ring), &names(&["a.pta", "b__x.pta"]));
    assert_eq!(built.len(), 2);
    assert_eq!(built[0].2, [0]);
    assert_eq!(built[1].2, [1]);
}
