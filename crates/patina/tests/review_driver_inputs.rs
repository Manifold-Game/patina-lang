//! What the driver says of inputs it cannot use (review findings BK5's driver half,
//! BK7's archetype check and R12's `mod.toml` comment): a script that is not UTF-8,
//! a data file that is not, an archetype that carries a component without all its
//! parts, and a comment after the mod's id.

mod review_driver_support;

use review_driver_support::{backend, edit, open, snapshot};

#[test]
fn bk5_a_script_that_is_not_utf8_is_an_error_at_its_first_bad_byte() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    assert!(s.build(true, false).unwrap().built);
    // The file saved as Latin-1: `é` is one byte, which is no UTF-8.
    let text = disk.text("mod/scripts/counter.pta").unwrap();
    let bytes = text.replace("Ten more!", "Ten mor\u{1}!").into_bytes();
    let bytes: Vec<u8> = bytes
        .into_iter()
        .map(|b| if b == 1 { 0xe9 } else { b })
        .collect();
    disk.put("mod/scripts/counter.pta", bytes);
    let before = snapshot(&disk);
    let out = s
        .build(true, false)
        .expect("an answer, not a failure to read");
    assert!(!out.built);
    assert_eq!(out.codes(), ["P0100"]);
    assert_eq!(
        out.diagnostics[0],
        "error[P0100]: `scripts/counter.pta` is not UTF-8 text: the byte here is no part of a character\n  --> scripts/counter.pta:9:29\n  |\n9 |             by.tell(\"Ten mor\n  |                             ^\n  = help: save the file as UTF-8\n"
    );
    assert_eq!(
        out.summary,
        "patina: patina-counter has 1 error(s); nothing written, so the game keeps the last code that compiled"
    );
    assert!(snapshot(&disk) == before, "nothing written");
    // Saved as UTF-8 again, it builds.
    disk.put(
        "mod/scripts/counter.pta",
        text.replace("Ten more!", "Ten moré!"),
    );
    assert!(s.build(true, false).unwrap().built);
}

#[test]
fn bk5_a_data_file_that_is_not_utf8_is_said_not_skipped_in_silence() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-door", &["test-patina"]);
    disk.put(
        "mod/data/items/odd.ron",
        b"ItemKind(id: \"patina-door:caf\xe9\")",
    );
    let out = s.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(
        out.notes,
        [
            "patina: warning: mod/data/items/odd.ron is not UTF-8 text: the assets it declares are not known to the scripts"
        ]
    );
}

#[test]
fn an_archetype_without_all_of_a_components_parts_is_an_error_at_its_file() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-counter", &[]);
    assert!(
        s.build(true, false).unwrap().built,
        "as committed, every part is listed"
    );
    disk.put(
        "mod/data/archetypes/half.ron",
        "Archetype(id: \"patina-counter:half\", components: {\"patina-counter:counter\": ()})\n",
    );
    let before = snapshot(&disk);
    let out = s.build(true, false).unwrap();
    assert!(!out.built);
    assert_eq!(out.codes(), ["P0605"]);
    let d = &out.raw[0];
    assert_eq!(d.file, "data/archetypes/half.ron");
    assert_eq!(
        d.message,
        "archetype `patina-counter:half` carries `Counter` without its part `patina-counter:counter--public`: list every part of a component (`patina-counter:counter`, `patina-counter:counter--public`)"
    );
    assert!(snapshot(&disk) == before, "nothing written");
    // The part listed, or the component made whole by a patch, builds.
    disk.put(
        "mod/data/archetypes/half.update.ron",
        "(target: \"patina-counter:half\", add: {\"patina-counter:counter--public\": ()})\n",
    );
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
}

#[test]
fn an_archetype_of_a_with_mod_is_named_by_its_folder() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(
        &backend,
        "patina-coin",
        &["test-patina", "test-patina-crew"],
    );
    let out = s.build(false, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    // The crew's patch loses the purse's owner part.
    let patch = disk
        .paths()
        .into_iter()
        .find(|p| p.starts_with("with/test-patina-crew/data/archetypes/"))
        .expect("the crew's patch");
    edit(
        &disk,
        &patch,
        "            \"patina-coin:coin_purse--owner\": (),\n",
        "",
    );
    let out = s.build(false, false).unwrap();
    assert!(!out.built);
    assert_eq!(out.codes(), ["P0605"]);
    assert_eq!(out.raw[0].file, patch);
}

#[test]
fn r12_a_comment_after_the_mods_id_is_no_part_of_it() {
    let Some(backend) = backend() else { return };
    let (disk, _) = open(&backend, "patina-counter", &[]);
    edit(
        &disk,
        "mod/mod.toml",
        "id = \"patina-counter\"",
        "id = \"patina-counter\"   # what the engine knows it by",
    );
    edit(
        &disk,
        "mod/mod.toml",
        "wasm = \"patina_counter.component.wasm\"",
        "wasm = \"patina_counter.component.wasm\" # written by patina build",
    );
    let mut s = review_driver_support::session(&disk, &backend, &[]);
    assert_eq!(s.m.id, "patina-counter");
    assert_eq!(s.m.wasm, "patina_counter.component.wasm");
    assert!(s.build(true, false).unwrap().built);
    assert!(disk.get("mod/patina_counter.component.wasm").is_some());
}

/// `[deps]` is read from `mod.toml`: an entry with a version, one with a table, a
/// table of its own, and whether each is optional. Nothing else is a dependency.
#[test]
fn deps_are_read_from_mod_toml() {
    let toml = "[package]\nid = \"m\"\noptional = true\n\n[deps]\n# what it stands on\nbase = \"^0.1\"   # the library\n\"test-patina\" = { version = \"^0.1\", optional = true }\n\n[deps.crew]\nversion = \"1\"\noptional = true\n\n[deps.plain]\nversion = \"1\"\n\n[runtime]\nmemory = \"scratch\"\n";
    assert_eq!(
        patina::driver::deps_of_mod_toml(toml),
        [
            ("base".to_string(), false),
            ("test-patina".to_string(), true),
            ("crew".to_string(), true),
            ("plain".to_string(), false),
        ]
    );
    assert!(patina::driver::deps_of_mod_toml("[package]\nid = \"m\"\n").is_empty());
}

/// A mod names its own assets and its dependencies' (decisions X1; the engine
/// checks a sound's owner the same way). An asset only a mod it does not depend on
/// declares is an error where the script names it, though the build can see that
/// mod's data (`--with`). Which mod declared an entry is what counts, never the
/// key's namespace: `test:coin_pickup` is `test-patina`'s.
#[test]
fn an_asset_of_a_mod_that_is_no_dependency_is_an_error_where_it_is_named() {
    let Some(backend) = backend() else { return };
    let (disk, mut s) = open(&backend, "patina-coin", &["test-patina"]);
    let out = s.build(true, false).unwrap();
    assert!(
        out.built,
        "as committed, the coin lists test-patina under [deps]: {:#?}",
        out.diagnostics
    );
    assert!(s.deps.contains("test-patina"), "{:?}", s.deps);

    // Without the line the sound is a stranger's.
    let deps = "[deps]\ntest-patina = \"^0.1\"\n";
    edit(&disk, "mod/mod.toml", deps, "");
    let before = snapshot(&disk);
    let out = s.build(true, false).unwrap();
    assert!(!out.built);
    assert_eq!(out.codes(), ["P0606"]);
    let d = &out.raw[0];
    assert_eq!(d.file, "scripts/coin.pta");
    assert_eq!(
        d.message,
        "`@test:coin_pickup` is declared by the mod `test-patina`, which this mod does not depend on"
    );
    assert!(
        out.diagnostics[0].contains("add `test-patina = \"*\"` under `[deps]` in mod.toml"),
        "{}",
        out.diagnostics[0]
    );
    assert!(snapshot(&disk) == before, "nothing written");

    // Any form of the entry makes it a dependency again.
    let toml = disk.text("mod/mod.toml").unwrap();
    for form in [
        "\n[deps]\ntest-patina = { version = \"^0.1\", optional = true }\n",
        "\n[deps.test-patina]\nversion = \"^0.1\"\n",
    ] {
        disk.put("mod/mod.toml", format!("{toml}{form}"));
        let out = s.build(true, false).unwrap();
        assert!(out.built, "{form}: {:#?}", out.diagnostics);
    }

    // What the mod lists by hand has no declaring mod, and is not checked.
    disk.put("mod/mod.toml", &toml);
    disk.put("mod/assets.txt", "sound test:coin_pickup\n");
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
}
