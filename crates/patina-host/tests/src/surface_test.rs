use super::*;

const TOY: &str = r#"{
  "version": 1,
  "kinds": {
    "actor": { "class": "attached", "shape": "body" },
    "points": { "class": "conserved", "shape": "bare" }
  },
  "modifiers": {
    "saved": { "class": "replicate", "on": ["var"] },
    "remote": { "class": "side", "side": "client", "on": ["kind:actor"] }
  },
  "sides": { "host": { "role": "authority" }, "client": { "role": "local" } },
  "contexts": {
    "hosted": { "side": "host", "within": "rollback", "begin": "toy.hosted.begin", "end": "toy.hosted.end" },
    "quiet": { "side": "client" }
  },
  "trigger_families": { "call": { "class": "call" } },
  "trigger_options": { "odds": { "class": "chance" } },
  "var_clauses": { "join": { "class": "merge" } },
  "types": { "reprs": { "thing": "entity" }, "handles": { "Actor": "carrier" }, "clock": "Clock" },
  "reserved": ["actor"],
  "words": { "holder": "actor" }
}"#;

#[test]
fn a_profile_reads_every_table() {
    let p = SurfaceProfile::parse(TOY).expect("a profile");
    assert_eq!(p.kind("actor").map(|k| k.class), Some(KindClass::Attached));
    assert_eq!(p.kind("points").map(|k| k.shape), Some(KindShape::Bare));
    assert_eq!(
        p.kind_words(KindClass::Conserved).collect::<Vec<_>>(),
        ["points"]
    );
    let saved = p.modifier("saved").expect("saved");
    assert_eq!(saved.class, ModifierClass::Replicate);
    assert_eq!(saved.on, [ModifierTarget::Var]);
    assert_eq!(
        p.modifier("remote").map(|m| m.on.clone()),
        Some(vec![ModifierTarget::Kind(Some("actor".into()))])
    );
    assert_eq!(p.side("client").map(|s| s.role), Some(SideRole::Local));
    assert_eq!(p.contexts["hosted"].within, Some(ModifierClass::Rollback));
    assert_eq!(
        p.contexts["hosted"].entries,
        Some(ContextEntries {
            begin: "toy.hosted.begin".into(),
            end: "toy.hosted.end".into()
        })
    );
    assert_eq!(p.contexts["quiet"].entries, None);
    assert_eq!(p.trigger_families["call"].class, TriggerClass::Call);
    assert_eq!(p.trigger_options["odds"].class, TriggerOptionClass::Chance);
    assert_eq!(p.var_clauses["join"].class, VarClauseClass::Merge);
    assert_eq!(p.types.handles["Actor"], crate::types::HandleRole::Carrier);
    assert_eq!(p.types.clock.as_deref(), Some("Clock"));
    assert!(p.is_reserved("actor") && !p.is_reserved("points"));
    assert_eq!(p.word("holder", "declaration"), "actor");
    assert_eq!(p.word("setting", "setting"), "setting");
}

#[test]
fn no_section_is_the_empty_profile() {
    let p = SurfaceProfile::from_json(&serde_json::Value::Null).unwrap();
    assert!(p.is_empty());
}

#[test]
fn a_profile_must_name_what_it_refers_to() {
    let bad = [
        (
            r#"{ "kinds": { "x": { "class": "nope", "shape": "body" } } }"#,
            "nope",
        ),
        (
            r#"{ "kinds": { "x": { "class": "attached" } } }"#,
            "no `shape`",
        ),
        (
            r#"{ "modifiers": { "m": { "class": "side", "side": "elsewhere" } } }"#,
            "no side `elsewhere`",
        ),
        (
            r#"{ "modifiers": { "m": { "class": "affine", "on": ["kind:ghost"] } } }"#,
            "kind `ghost`",
        ),
        (
            r#"{ "contexts": { "c": { "side": "nowhere" } } }"#,
            "no side `nowhere`",
        ),
        (
            r#"{ "sides": { "s": { "role": "authority" } }, "contexts": { "c": { "side": "s", "begin": "b" } } }"#,
            "or neither",
        ),
        (r#"{ "version": 2 }"#, "version 2"),
    ];
    for (text, why) in bad {
        let err = SurfaceProfile::parse(text).unwrap_err();
        assert!(err.contains(why), "{text}: {err}");
    }
}

#[test]
fn a_kind_says_its_side_and_what_it_hears() {
    let p = SurfaceProfile::parse(
        r#"{
          "kinds": {
            "actor": { "class": "attached", "shape": "body", "hears": { "forms": ["frame"] } },
            "cell": { "class": "per_handle", "shape": "body", "hears": { "prefix": "Cell." } },
            "pen": { "class": "tool", "shape": "body", "side": "editor",
                     "hears": { "only": "stroke" } },
            "bag": { "class": "per_handle_with_state", "shape": "body",
                     "hears": { "prefix": "Bag.", "also": ["press"] } }
          },
          "sides": { "editor": { "role": "editor" } },
          "handler_forms": { "frame": { "class": "every_tick" } }
        }"#,
    )
    .expect("a profile");
    let pen = p.kind("pen").expect("declared");
    assert_eq!(pen.side.as_deref(), Some("editor"));
    assert_eq!(pen.hears.only.as_deref(), Some("stroke"));
    assert_eq!(p.kind("bag").expect("declared").hears.also, ["press"]);
    assert_eq!(
        p.handler_form("frame").map(|f| f.class),
        Some(HandlerFormClass::EveryTick)
    );
    assert!(p.claimed_by_a_prefix("Cell.placed"));
    assert!(p.claimed_by_a_prefix("Bag.load"));
    assert!(!p.claimed_by_a_prefix("use"));
    // A side or a form a kind names must be declared.
    let err = SurfaceProfile::parse(
        r#"{ "kinds": { "pen": { "class": "tool", "shape": "body", "side": "editor" } } }"#,
    )
    .unwrap_err();
    assert_eq!(err, "surface: kind `pen` names no side `editor`");
    let err = SurfaceProfile::parse(
        r#"{ "kinds": { "actor": { "class": "attached", "shape": "body",
                                   "hears": { "forms": ["frame"] } } } }"#,
    )
    .unwrap_err();
    assert_eq!(
        err,
        "surface: kind `actor` takes a handler form `frame` the host doesn't declare"
    );
}

#[test]
fn a_kind_names_its_receivers_and_a_profile_its_host_forms() {
    let p = SurfaceProfile::parse(
        r#"{
          "version": 1,
          "kinds": {
            "actor": { "class": "attached", "shape": "body",
                       "receivers": { "me": "carrier" } },
            "tile": { "class": "per_handle", "shape": "body",
                      "receivers": { "tile": "global" } }
          },
          "host_forms": ["guest:spawn", "guest:ui.open*"]
        }"#,
    )
    .expect("a profile");
    assert_eq!(p.receiver("actor", "me"), Some(Receiver::Carrier));
    assert_eq!(p.receiver("tile", "me"), None);
    assert!(p.is_receiver("tile", Receiver::Global));
    assert!(!p.is_receiver("me", Receiver::Global));
    assert!(p.is_host_form("guest:spawn") && !p.is_host_form("guest:spawn.many"));
    assert!(p.is_host_form("guest:ui.open") && p.is_host_form("guest:ui.open_for"));
    let bad = r#"{ "version": 1, "kinds": { "actor": { "class": "attached",
        "shape": "body", "receivers": { "me": "owner" } } } }"#;
    assert!(
        SurfaceProfile::parse(bad)
            .unwrap_err()
            .contains("receiver `me` is `owner`")
    );
}

#[test]
fn a_member_is_written_under_another_name() {
    let p = SurfaceProfile::parse(r#"{ "version": 1, "written_as": { "tile_as": "tile_at" } }"#)
        .expect("a profile");
    assert_eq!(p.written_as("tile_as"), Some("tile_at"));
    assert_eq!(p.written_as("tile_at"), None);
    let twice =
        SurfaceProfile::parse(r#"{ "version": 1, "written_as": { "tile_as": "tile_near" } }"#)
            .expect("a profile");
    assert!(crate::words::merge([("a", &p), ("b", &twice)]).is_err());
    assert_eq!(
        crate::words::merge([("a", &p), ("b", &p)])
            .expect("they agree")
            .written_as("tile_as"),
        Some("tile_at")
    );
}

#[test]
fn a_profile_declares_its_group_kinds() {
    let p = SurfaceProfile::parse(
        r#"{ "version": 1, "groups": { "crew_kind": { "word": "crew", "files": "crew_kinds" } } }"#,
    )
    .expect("a profile");
    let crew = p.group("crew_kind").expect("a group kind");
    assert_eq!(
        (crew.word.as_str(), crew.files.as_str()),
        ("crew", "crew_kinds")
    );
    assert_eq!(p.group_word(), "crew");
    assert!(p.group("item").is_none());
    assert_eq!(SurfaceProfile::default().group_word(), "group");
    let other = SurfaceProfile::parse(
        r#"{ "version": 1, "groups": { "crew_kind": { "word": "band", "files": "bands" } } }"#,
    )
    .expect("a profile");
    assert!(crate::words::merge([("a", &p), ("b", &other)]).is_err());
    assert!(
        SurfaceProfile::parse(r#"{ "version": 1, "groups": { "crew_kind": { "word": "crew" } } }"#)
            .unwrap_err()
            .contains("no `files`")
    );
}

#[test]
fn a_profile_declares_its_scope_words() {
    let p = SurfaceProfile::parse(r#"{ "version": 1, "scopes": ["deck"] }"#).expect("a profile");
    assert_eq!(p.scopes, ["deck"]);
    let q = SurfaceProfile::parse(r#"{ "version": 1, "scopes": ["deck", "fleet"] }"#)
        .expect("a profile");
    let both = crate::words::merge([("a", &p), ("b", &q)]).expect("scope words join");
    assert_eq!(both.scopes, ["deck", "fleet"]);
}

#[test]
fn a_profile_declares_its_surface_marks() {
    let p = SurfaceProfile::parse(
        r#"{
          "version": 1,
          "marks": {
            "cached": { "on": "fn" },
            "hinted": { "on": "fn", "breaking": false }
          }
        }"#,
    )
    .expect("a profile");
    assert_eq!(
        p.marks.get("cached"),
        Some(&MarkDecl {
            on: MarkOn::Fn,
            breaking: true
        })
    );
    assert!(!p.marks["hinted"].breaking);
    let bad = r#"{ "version": 1, "marks": { "cached": { "on": "var" } } }"#;
    assert!(
        SurfaceProfile::parse(bad)
            .unwrap_err()
            .contains("`on` is `var`")
    );
}

#[test]
fn a_profile_names_the_globals_and_events_that_play_its_roles_and_the_part_events_waited() {
    let p = SurfaceProfile::parse(
        r#"{ "version": 1,
             "globals": { "world": "stage", "data": "records" },
             "event_roles": { "settings_changed": "retuned" },
             "part_waits": { "Mover.arrived": "Actor.moved" } }"#,
    )
    .expect("a profile");
    use crate::roles::{EventRole, GlobalRole};
    assert_eq!(p.global_for(GlobalRole::World), Some("stage"));
    assert_eq!(p.global_for(GlobalRole::Data), Some("records"));
    assert_eq!(p.event_for(EventRole::SettingsChanged), Some("retuned"));
    assert_eq!(p.part_waits["Mover.arrived"], "Actor.moved");
    let none = SurfaceProfile::parse(r#"{ "version": 1 }"#).expect("an empty profile");
    assert_eq!(none.global_for(GlobalRole::World), None);
    assert_eq!(none.event_for(EventRole::SettingsChanged), None);
    let err = SurfaceProfile::parse(r#"{ "version": 1, "globals": { "sky": "sky" } }"#)
        .expect_err("no role `sky`");
    assert!(err.contains("has no role `sky`"), "{err}");
}
