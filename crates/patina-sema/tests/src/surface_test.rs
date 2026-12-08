use super::{Words, a};
use crate::surface::SurfaceProfile;

#[test]
fn a_noun_is_the_hosts_word_else_the_cores_neutral_one() {
    let host = SurfaceProfile::parse(r#"{ "words": { "holder": "component" } }"#).unwrap();
    let words = Words(&host);
    assert_eq!(words.noun("holder"), "component");
    assert_eq!(words.noun("holders"), "units");
    assert_eq!(words.noun("carrier"), "entity");
    let none = SurfaceProfile::default();
    assert_eq!(Words(&none).noun("holder"), "unit");
}

#[test]
fn a_noun_takes_its_article() {
    assert_eq!(a("component"), "a component");
    assert_eq!(a("entity"), "an entity");
    assert_eq!(a("unit"), "a unit");
}

#[test]
fn a_messages_modifier_and_side_words_are_the_hosts() {
    let host = SurfaceProfile::parse(
        r#"{
            "modifiers": {
                "sync": { "class": "replicate", "on": ["var"] },
                "client": { "class": "side", "side": "near", "on": ["var"] }
            },
            "sides": { "near": { "role": "local" } },
            "words": { "held": "items or coins" }
        }"#,
    )
    .unwrap();
    let words = Words(&host);
    assert_eq!(
        words.modifier_word(crate::surface::ModifierClass::Replicate, "replicated"),
        "sync"
    );
    assert_eq!(words.local_side_word(), "client");
    assert_eq!(words.noun("held"), "items or coins");
    let none = SurfaceProfile::default();
    let neutral = Words(&none);
    assert_eq!(
        neutral.modifier_word(crate::surface::ModifierClass::Rollback, "rollback"),
        "rollback"
    );
    assert_eq!(neutral.local_side_word(), "local");
    assert_eq!(neutral.noun("held"), "conserved or unique values");
    assert_eq!(neutral.noun("authority code"), "the authority's code");
}
