use super::*;

const TOY: &str = r#"{"patina-host":1,"id":"toy","version":"host toy (contract 1)","manifests":[],"usage":["check <dir>"]}"#;

#[test]
fn an_answer_is_read() {
    let d = Describe::parse(TOY).unwrap();
    assert_eq!(
        d,
        Describe {
            protocol: 1,
            id: "toy".into(),
            version: "host toy (contract 1)".into(),
            manifests: vec![],
            usage: vec!["check <dir>".into()],
        }
    );
    // Only the protocol and the id are needed.
    let d = Describe::parse(r#"{"patina-host":1,"id":"m","manifests":["mod.toml"]}"#).unwrap();
    assert_eq!(
        (d.version.as_str(), d.manifests),
        ("", vec!["mod.toml".to_string()])
    );
    assert!(Describe::parse("usage: patina …").is_err());
    assert!(
        Describe::parse(r#"{"id":"toy"}"#)
            .unwrap_err()
            .contains("patina-host")
    );
}

#[test]
fn a_newer_protocol_says_update_patina() {
    let program = Path::new("patina-toy");
    let mut d = Describe::parse(TOY).unwrap();
    assert!(d.check("toy", program).is_ok());
    d.protocol = HOST_PROTOCOL + 1;
    let e = d.check("toy", program).unwrap_err();
    assert_eq!(e.kind, Kind::Protocol);
    assert_eq!(e.hint.as_deref(), Some("update patina"));
    d.protocol = 0;
    let e = d.check("toy", program).unwrap_err();
    assert!(
        e.message.contains("older than this patina supports"),
        "{}",
        e.message
    );
}

#[test]
fn a_program_must_be_the_host_it_was_found_for() {
    let d = Describe::parse(TOY).unwrap();
    let e = d.check("net", Path::new("patina-net")).unwrap_err();
    assert_eq!(e.kind, Kind::NotAHost);
    assert!(
        e.message.ends_with("says it is host \"toy\", not \"net\""),
        "{}",
        e.message
    );
}

#[test]
fn the_cache_answers_until_the_program_changes() {
    let dir = std::env::temp_dir().join(format!("patina-describe-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Not a program: asked, it would not start. The cache answers for it while it is
    // the file it was.
    let program = dir.join("patina-toy");
    std::fs::write(&program, "built once").unwrap();
    let (size, modified) = stamp(&program).unwrap();
    let mut cache = Cache::load(Some(dir.join(CACHE_FILE)));
    cache.programs.insert(
        program.to_string_lossy().into_owned(),
        serde_json::json!({
            "size": size,
            "modified": modified,
            "describe": Describe::parse(TOY).unwrap().to_json(),
        }),
    );
    cache.changed = true;
    cache.save();
    let mut cache = Cache::load(Some(dir.join(CACHE_FILE)));
    assert_eq!(cache.describe(&program).unwrap().id, "toy");
    // Rebuilt: asked again.
    std::fs::write(&program, "built twice, longer").unwrap();
    let e = cache.describe(&program).unwrap_err();
    assert!(e.contains("would not start"), "{e}");
}
