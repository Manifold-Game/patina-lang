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
