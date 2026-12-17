use super::*;
use crate::front::Kind;

/// A fresh folder for test `name`.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("patina-find-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A program `name` in `dir`, that this system can run (by its mode, on Unix).
fn program(dir: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    file
}

/// What a program is named on this system: `patina-<id>.exe` on Windows.
fn exe(id: &str) -> String {
    format!("patina-{id}{}", std::env::consts::EXE_SUFFIX)
}

fn places(root: &Path) -> Places {
    Places {
        links: BTreeMap::new(),
        front_dir: Some(root.join("front")),
        path_dirs: vec![root.join("path1"), root.join("path2")],
        exts: exts(None),
    }
}

#[test]
fn a_link_wins_over_a_sibling_which_wins_over_path() {
    let root = folder("order");
    let mut p = places(&root);
    let on_path = program(&root.join("path2"), &exe("toy"));
    assert_eq!(
        p.program("toy").unwrap(),
        Some(Program {
            id: "toy".into(),
            path: on_path,
            found: Found::Path
        })
    );
    let sibling = program(&root.join("front"), &exe("toy"));
    assert_eq!(p.program("toy").unwrap().unwrap().path, sibling);
    assert_eq!(p.program("toy").unwrap().unwrap().found, Found::Sibling);
    let linked = program(&root.join("dev"), &exe("toy"));
    p.links.insert("toy".into(), linked.clone());
    let found = p.program("toy").unwrap().unwrap();
    assert_eq!((found.path, found.found), (linked, Found::Link));
    assert_eq!(p.program("other").unwrap(), None);
}

#[test]
fn the_first_path_folder_that_has_it_wins() {
    let root = folder("path-order");
    let p = places(&root);
    let first = program(&root.join("path1"), &exe("net"));
    program(&root.join("path2"), &exe("net"));
    assert_eq!(p.program("net").unwrap().unwrap().path, first);
}

#[test]
fn a_link_to_a_file_that_is_gone_is_an_error() {
    let root = folder("gone");
    let mut p = places(&root);
    program(&root.join("front"), &exe("toy"));
    p.links
        .insert("toy".into(), root.join("dev").join(exe("toy")));
    let e = p.program("toy").unwrap_err();
    assert_eq!(e.kind, Kind::BrokenLink);
    assert!(e.hint.unwrap().contains("patina hosts unlink toy"));
}

#[test]
fn known_hosts_are_links_and_siblings_not_path() {
    let root = folder("known");
    let mut p = places(&root);
    program(&root.join("front"), &exe("manifold"));
    program(&root.join("front"), &exe("toy"));
    // Not a host's program: no valid id, or not a program.
    program(&root.join("front"), &exe("Bad_Id"));
    std::fs::write(root.join("front").join("patina-toy.d"), "").unwrap();
    program(&root.join("path1"), &exe("net"));
    let linked = program(&root.join("dev"), &exe("toy"));
    p.links.insert("toy".into(), linked.clone());
    let known: Vec<(String, Found)> = p.known().into_iter().map(|k| (k.id, k.found)).collect();
    assert_eq!(
        known,
        vec![
            ("toy".to_string(), Found::Link),
            ("manifold".to_string(), Found::Sibling)
        ]
    );
    let all: Vec<String> = p.all().into_iter().map(|k| k.id).collect();
    assert_eq!(all, ["toy", "manifold", "net"]);
}

#[test]
fn pathext_names_the_extensions_on_windows() {
    if cfg!(windows) {
        assert_eq!(exts(Some(".EXE;.Cmd;;bad")), [".exe", ".cmd"]);
        assert_eq!(exts(None), [".com", ".exe", ".bat", ".cmd"]);
        let root = folder("pathext");
        let p = places(&root);
        let cmd = program(&root.join("path1"), "patina-script.cmd");
        assert_eq!(p.program("script").unwrap().unwrap().path, cmd);
    } else {
        assert_eq!(exts(Some(".EXE")), [""]);
    }
}

#[test]
fn links_round_trip_through_their_file() {
    let mut links = BTreeMap::new();
    links.insert(
        "toy".to_string(),
        PathBuf::from(r"C:\src\patina-lang\target\debug\patina-toy.exe"),
    );
    links.insert("net".to_string(), PathBuf::from("/home/o'brien/patina-net"));
    let text = links_text(&links);
    assert!(
        text.contains(r"toy = 'C:\src\patina-lang\target\debug\patina-toy.exe'"),
        "{text}"
    );
    assert!(
        text.contains(r#"net = "/home/o'brien/patina-net""#),
        "{text}"
    );
    assert_eq!(parse_links(&text, Path::new("hosts.toml")).unwrap(), links);
}

#[test]
fn a_links_file_line_that_is_not_a_link_is_named() {
    let e = parse_links("[links]\ntoy = 'a'\n../x = 'b'\n", Path::new("hosts.toml")).unwrap_err();
    assert_eq!(e.kind, Kind::Config);
    assert!(
        e.message.starts_with("hosts.toml:3: not a link"),
        "{}",
        e.message
    );
    assert!(parse_links("[links]\ntoy = unquoted\n", Path::new("h")).is_err());
    // Other tables are left alone.
    assert!(
        parse_links("[other]\nx = 1\n", Path::new("h"))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        parse_links("[links]\nx = \"a\\\\b\\u0041\" # note\n", Path::new("h")).unwrap()["x"],
        PathBuf::from("a\\bA")
    );
}
