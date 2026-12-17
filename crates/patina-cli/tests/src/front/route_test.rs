use super::*;
use crate::front::Kind;

/// A fresh folder for test `name`, holding `files` (path, text).
fn tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-route-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (path, text) in files {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    dir
}

const TOY: &str = "[package]\nname = \"p\"\nhost = \"toy\"\n";

fn manifold() -> Vec<String> {
    vec!["mod.toml".to_string()]
}

fn owners(m: &[String]) -> Vec<Owner<'_>> {
    vec![Owner {
        id: "manifold",
        manifests: m,
    }]
}

#[test]
fn host_ids_are_short_lowercase_words() {
    for good in ["toy", "manifold", "a", "my-host2", &"a".repeat(32)] {
        assert!(valid_id(good), "{good}");
    }
    for bad in [
        "",
        "Toy",
        "2d",
        "-x",
        "a_b",
        "../toy",
        "C:\\x",
        "to y",
        &"a".repeat(33),
    ] {
        assert!(!valid_id(bad), "{bad}");
    }
}

#[test]
fn package_host_reads_the_package_table_only() {
    assert_eq!(package_host(TOY).as_deref(), Some("toy"));
    assert_eq!(
        package_host("[package]\nhost = 'net' # the net host\n").as_deref(),
        Some("net")
    );
    assert_eq!(package_host("[other]\nhost = \"x\"\n"), None);
    assert_eq!(package_host("[package]\nname = \"p\"\n"), None);
    assert_eq!(
        package_host("[package] # the package\nhost = bare\n").as_deref(),
        Some("bare")
    );
}

#[test]
fn nested_projects_the_nearest_decides() {
    let m = manifold();
    let dir = tree(
        "nested",
        &[
            ("patina.toml", TOY),
            ("inner/patina.toml", "[package]\nhost = \"net\"\n"),
            ("inner/scripts/a.pta", ""),
        ],
    );
    let p = find_project(&dir.join("inner/scripts"), &owners(&m)).unwrap();
    assert_eq!(p.host, "net");
    assert_eq!(p.dir, dir.join("inner"));
    assert_eq!(p.manifest, dir.join("inner").join("patina.toml"));
    let p = find_project(&dir, &owners(&m)).unwrap();
    assert_eq!(p.host, "toy");
}

#[test]
fn a_file_inside_scripts_is_its_project_s() {
    let m = manifold();
    let dir = tree("file", &[("patina.toml", TOY), ("scripts/garden.pta", "")]);
    let p = find_project(&dir.join("scripts/garden.pta"), &owners(&m)).unwrap();
    assert_eq!((p.host.as_str(), p.dir), ("toy", dir));
}

#[test]
fn an_owned_manifest_wins_in_its_folder() {
    let m = manifold();
    let dir = tree("both", &[("patina.toml", TOY), ("mod.toml", "")]);
    let p = find_project(&dir, &owners(&m)).unwrap();
    assert_eq!(p.host, "manifold");
    assert_eq!(p.manifest, dir.join("mod.toml"));
    // A host that isn't known owns nothing.
    assert_eq!(find_project(&dir, &[]).unwrap().host, "toy");
}

#[test]
fn a_patina_toml_must_name_a_host_id() {
    let dir = tree("nohost", &[("patina.toml", "[package]\nname = \"p\"\n")]);
    let e = find_project(&dir, &[]).unwrap_err();
    assert_eq!(e.kind, Kind::NoHostNamed);
    assert!(
        e.message.ends_with("patina.toml names no host"),
        "{}",
        e.message
    );
    assert!(e.hint.unwrap().contains("host = \"toy\""));
    assert_eq!(e.about.project.as_deref(), Some(dir.as_path()));

    let dir = tree(
        "badid",
        &[("patina.toml", "[package]\nhost = \"../bin/x\"\n")],
    );
    let e = find_project(&dir, &[]).unwrap_err();
    assert_eq!(e.kind, Kind::BadHostId);
    assert!(
        e.message
            .contains("names host \"../bin/x\", which is not a host id")
    );
}

#[test]
fn nothing_found_names_the_folder_and_the_manifests() {
    let m = manifold();
    let dir = tree("none", &[("scripts/a.pta", "")]);
    let e = find_project(&dir.join("scripts"), &owners(&m)).unwrap_err();
    assert_eq!(e.kind, Kind::NoProject);
    assert!(e.message.contains("no patina project in"), "{}", e.message);
    assert!(e.message.contains("scripts"), "{}", e.message);
    assert!(e.hint.unwrap().contains("patina.toml, mod.toml"));
}

#[test]
fn two_owners_in_one_folder_are_named_not_guessed() {
    let a = vec!["a.toml".to_string()];
    let b = vec!["b.toml".to_string()];
    let both = [
        Owner {
            id: "a",
            manifests: &a,
        },
        Owner {
            id: "b",
            manifests: &b,
        },
    ];
    let dir = tree("two", &[("a.toml", ""), ("b.toml", "")]);
    let e = find_project(&dir, &both).unwrap_err();
    assert_eq!(e.kind, Kind::Ambiguous);
    assert!(
        e.message.contains("a owns a.toml, b owns b.toml"),
        "{}",
        e.message
    );
}

#[test]
fn routing_takes_the_named_path_else_the_current_folder() {
    let m = manifold();
    let dir = tree(
        "route",
        &[
            ("garden/patina.toml", TOY),
            ("mod/mod.toml", ""),
            ("engine/README", ""),
            ("loose/x.pta", ""),
        ],
    );
    let args = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    // The current folder, when no argument is a path.
    let p = route(
        &args(&["Counter.total", "--ticks", "3"]),
        &dir.join("garden"),
        &owners(&m),
    );
    assert_eq!(p.unwrap().host, "toy");
    // The project named, not an option's value before it.
    let p = route(&args(&["--engine", "engine", "mod"]), &dir, &owners(&m)).unwrap();
    assert_eq!(p.host, "manifold");
    // A flag's neighbour is still tried, after the rest.
    let p = route(&args(&["--fresh", "garden"]), &dir, &owners(&m)).unwrap();
    assert_eq!(p.host, "toy");
    // A named path in no project is that path's error, not the current folder's host.
    let loose = dir.join("loose");
    let e = route(
        &args(&[loose.to_str().unwrap()]),
        &dir.join("garden"),
        &owners(&m),
    )
    .unwrap_err();
    assert_eq!(e.kind, Kind::NoProject);
    // A path that isn't there, typed outside any project, is named as missing.
    let e = route(
        &args(&["hosts/toy/examples/counter", "Counter.total"]),
        &dir,
        &owners(&m),
    )
    .unwrap_err();
    assert_eq!(e.kind, Kind::Io);
    assert_eq!(
        e.message,
        "hosts/toy/examples/counter: no such folder or file"
    );
}

#[test]
fn named_paths_put_option_values_last() {
    let dir = tree("named", &[("a/x", ""), ("b/x", "")]);
    let args = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        named_paths(&args(&["--with", "a", "b", "nothere", "-"]), &dir),
        vec![dir.join("b"), dir.join("a")]
    );
    assert_eq!(
        named_paths(&args(&["--x=1", "a"]), &dir),
        vec![dir.join("a")]
    );
}
