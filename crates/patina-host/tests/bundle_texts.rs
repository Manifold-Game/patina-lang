//! A host bundle read from its files' text, with only the parts every host has: a
//! host description and its WIT packages. The payload schemas, the signature list
//! and the brain hook tables are a host's to add (Manifold adds all three).

use patina_host::{HostBundle, WitSources};

const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "kinds": {
    "Console": { "members": { "print": { "function": "toy:host/console.print", "effect": "write" } } }
  }
}"#;

fn wit() -> WitSources {
    WitSources {
        packages: vec![(
            "toy-host".into(),
            vec![(
                "toy-host/console.wit".into(),
                "package toy:host@0.1.0;\n\ninterface console {\n    print: func(msg: string);\n}\n"
                    .into(),
            )],
        )],
    }
}

#[test]
fn a_bundle_needs_no_contract_and_no_signatures() {
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit()).expect("a bundle");
    assert!(bundle.schemas.payloads.is_empty());
    assert!(bundle.schemas.types.is_empty());
    assert!(bundle.signatures.is_empty());
    assert!(bundle.description.brain_hooks.is_none());
    assert!(bundle.description.types.contains_key("Console"));
    assert!(bundle.wit.resolve().is_ok(), "its WIT parses");
}

#[test]
fn the_signature_list_is_read_when_given() {
    let signatures = "# a comment\n\ntoy:host/console.print sig1:abc\n";
    let bundle = HostBundle::from_texts(HOST_JSON, None, Some(signatures), wit()).unwrap();
    assert_eq!(
        bundle.signature("toy:host/console", "print"),
        Some("sig1:abc")
    );
    let without = HostBundle::from_texts(HOST_JSON, None, None, wit()).unwrap();
    assert_ne!(bundle.digest, without.digest, "the digest covers the list");
}

#[test]
fn a_contract_given_is_still_read_whole() {
    let err = HostBundle::from_texts(HOST_JSON, Some("{"), None, wit()).unwrap_err();
    assert!(err.starts_with("contract.json:"), "{err}");
}

/// A description that says `types` (the name for the host's built-in types since the
/// surface profile took `kinds`) and a `surface` section.
#[test]
fn a_description_says_types_and_its_surface() {
    let json = r#"{
  "types": {
    "Console": { "members": { "print": { "function": "toy:host/console.print", "effect": "write" } } }
  },
  "surface": { "kinds": { "actor": { "class": "attached", "shape": "body" } } }
}"#;
    let bundle = HostBundle::from_texts(json, None, None, wit()).unwrap();
    assert!(bundle.description.types.contains_key("Console"));
    assert!(bundle.description.surface.kind("actor").is_some());
}

/// A host layer gives a bundle its words when the host's own description has none.
#[test]
fn a_surface_merged_in_is_in_the_digest() {
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit()).unwrap();
    assert!(bundle.description.surface.is_empty());
    let digest = bundle.digest;
    let merged = bundle
        .with_surface(r#"{ "kinds": { "actor": { "class": "attached", "shape": "body" } } }"#)
        .unwrap();
    assert!(merged.description.surface.kind("actor").is_some());
    assert_ne!(merged.digest, digest);
}

/// A side's table of refusals: the effects code on it can't have, each with the
/// error it says. An effect the compiler doesn't know, or a refusal with no code or
/// message, is refused when the profile is read.
#[test]
fn a_side_says_which_effects_it_refuses() {
    use patina_host::surface::SurfaceProfile;
    let profile = SurfaceProfile::parse(
        r#"{ "sides": { "view": { "role": "local", "refuses": {
            "wait": { "code": "T0001", "message": "view code can't wait", "help": "start a task" },
            "emit": { "code": "T0002", "message": "view code can't emit" } } } } }"#,
    )
    .unwrap();
    let view = profile.side("view").unwrap();
    assert_eq!(view.refuses["wait"].code, "T0001");
    assert_eq!(view.refuses["wait"].help.as_deref(), Some("start a task"));
    assert_eq!(view.refuses["emit"].help, None);
    let unknown = SurfaceProfile::parse(
        r#"{ "sides": { "view": { "role": "local", "refuses": { "fly": { "code": "T", "message": "m" } } } } }"#,
    )
    .unwrap_err();
    assert!(
        unknown.contains("no effect this compiler knows"),
        "{unknown}"
    );
    let bare = SurfaceProfile::parse(
        r#"{ "sides": { "view": { "role": "local", "refuses": { "wait": { "code": "T" } } } } }"#,
    )
    .unwrap_err();
    assert!(bare.contains("needs a `code` and a `message`"), "{bare}");
}
