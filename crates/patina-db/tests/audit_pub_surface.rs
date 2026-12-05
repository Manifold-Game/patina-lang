//! What is `pub` is `pub` all the way down [X4]: a `pub` component's `pub fn`s,
//! `pub event`s and `pub var`s name only `pub` types (P0417), and a dependent given a
//! surface that names a type its mod keeps private is refused, never crashes
//! (independent audit, 2026-12-05, findings 1 and 2). Without an engine each test
//! passes without building.

mod review_sema_support;
use patina_db::Db;
use review_sema_support::{Out, assets, backend, build};

fn said(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn a_pub_components_pub_members_name_only_pub_types() {
    let Some(o) = build(&[(
        "scripts/vault.pta",
        "struct Secret { n: int }
enum Mood { glad, sad }

pub component Vault {
    var n = 0
    pub var kept: Secret? = none
    pub var mood = Mood.glad
    pub event leaked(s: Secret)

    pub fn peek() -> Secret {
        return Secret(n: n)
    }

    pub fn put(s: Secret) {
        n = s.n
    }

    pub fn moods() -> [Mood] => [.glad]

    fn private_peek() -> Secret {
        return Secret(n: n)
    }
}

component Hidden {
    pub fn peek() -> Secret {
        return Secret(n: 1)
    }
}
",
    )]) else {
        return;
    };
    assert_eq!(
        said(&o),
        [
            ("P0417", 6, "Secret".to_string()),
            ("P0417", 7, "Mood".to_string()),
            ("P0417", 8, "Secret".to_string()),
            ("P0417", 10, "Secret".to_string()),
            ("P0417", 14, "Secret".to_string()),
            ("P0417", 18, "Mood".to_string()),
        ]
    );
    let first = &o.errors()[0];
    assert_eq!(
        first.message,
        "`Vault.kept` is `pub`, and `Secret` isn't: another mod couldn't say what it holds"
    );
}

#[test]
fn pub_types_in_a_pub_components_members_build() {
    let Some(o) = build(&[(
        "scripts/vault.pta",
        "pub struct Secret { n: int }
pub enum Mood { glad, sad }

pub component Vault {
    var n = 0
    pub var mood = Mood.glad
    pub event leaked(s: Secret)

    pub fn peek() -> Secret {
        return Secret(n: n)
    }

    pub fn mood_now() -> Mood => mood
}
",
    )]) else {
        return;
    };
    o.clean();
}

/// A dependency built by a compiler that let a private type onto its surface (finding
/// 1: the dependent took the call's value as nothing, and lowering crashed).
#[test]
fn a_surface_naming_a_private_type_is_refused_not_a_crash() {
    let Some(backend) = backend() else { return };
    let mut dep = Db::new(backend.clone());
    dep.set_assets(assets());
    dep.set_file(
        "scripts/vault.pta",
        "struct Secret { n: int }
enum Mood { glad, sad }
pub component Vault {
    var n = 0
    pub fn peek() -> Secret {
        return Secret(n: n)
    }
    pub fn mood() -> Mood => .glad
    pub fn put(s: Secret) {
        n = s.n
    }
}
"
        .to_string(),
    );
    let surface = dep.interface("vaults");
    assert!(surface.text.contains("-> Secret"), "{}", surface.text);
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_interfaces(vec![surface]);
    db.set_file(
        "scripts/thief.pta",
        "component Thief {
    var got = 0
    on use(by: Player with Vault) {
        let s = by.Vault.peek()
        got = s.n
        let m = by.Vault.mood()
        by.Vault.put(s)
    }
}
"
        .to_string(),
    );
    let b = db.build("game", &Default::default());
    let errors: Vec<(&str, String)> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert!(!errors.is_empty(), "it built");
    assert!(errors.iter().all(|(c, _)| *c == "P0417"), "{errors:#?}");
    assert!(
        errors.iter().any(|(_, m)| m
            == "`vaults`'s `Vault.peek` is `pub`, and `Secret` isn't `pub` in `vaults`: this mod couldn't say what it is"),
        "{errors:#?}"
    );
}
