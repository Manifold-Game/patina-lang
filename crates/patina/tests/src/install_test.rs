use super::*;

/// A fresh folder under the target directory's scratch space (never the system's
/// temporary folder, which may be memory).
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/install-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bundle(at: &Path) {
    let wit = at.join("crates/manifold-wasm-abi/wit");
    std::fs::create_dir_all(&wit).unwrap();
    std::fs::write(wit.join("host.json"), "{}").unwrap();
    std::fs::create_dir_all(at.join("crates/manifold-contract")).unwrap();
    std::fs::write(at.join("crates/manifold-contract/signatures.txt"), "").unwrap();
    std::fs::create_dir_all(at.join("docs/engine-content")).unwrap();
}

#[test]
fn an_install_is_the_folder_above_bin() {
    assert_eq!(
        root_of(Path::new("/opt/patina/bin/patina")),
        Some(PathBuf::from("/opt/patina"))
    );
    assert_eq!(root_of(Path::new("/work/target/release/patina")), None);
}

#[test]
fn a_mod_s_sdk_picks_its_bundle() {
    let root = scratch("picks");
    bundle(&root.join("sdk/0.2"));
    assert_eq!(sdk(&root, Some("0.2")), Some(root.join("sdk/0.2")));
    assert_eq!(sdk(&root, Some("0.3")), None);
    // With one SDK, a mod that names none takes it.
    assert_eq!(sdk(&root, None), Some(root.join("sdk/0.2")));
    // With two, it must name one.
    bundle(&root.join("sdk/0.3"));
    assert_eq!(sdk(&root, None), None);
    assert_eq!(sdks(&root), ["0.2", "0.3"]);
    // A folder without the three paths is no SDK.
    std::fs::create_dir_all(root.join("sdk/0.9/crates")).unwrap();
    assert_eq!(sdk(&root, Some("0.9")), None);
    assert_eq!(sdks(&root), ["0.2", "0.3"]);
}

#[test]
fn the_packer_sits_in_bin() {
    let root = scratch("packer");
    assert_eq!(packer(&root), None);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let name = if cfg!(windows) {
        "cargo-mod.exe"
    } else {
        "cargo-mod"
    };
    std::fs::write(root.join("bin").join(name), "").unwrap();
    assert_eq!(packer(&root), Some(root.join("bin").join(name)));
}

#[test]
fn mod_toml_names_its_sdk() {
    let text = "[package]\nid = \"m\"\nsdk = \"0.2\"   # the track\n\n[deps]\nsdk = \"9\"\n";
    assert_eq!(package_value(text, "sdk").as_deref(), Some("0.2"));
    assert_eq!(package_value(text, "id").as_deref(), Some("m"));
    assert_eq!(package_value("[package]\nid = \"m\"\n", "sdk"), None);
}

#[test]
fn sdk_toml_says_where_it_came_from() {
    let root = scratch("origin");
    std::fs::write(
        root.join("SDK.toml"),
        "track = \"0.2\"\ncontract = \"0.2.0\"\nengine = \"7a5f8818d7\"\n",
    )
    .unwrap();
    assert_eq!(
        sdk_origin(&root),
        (Some("7a5f8818d7".into()), Some("0.2.0".into()))
    );
}
