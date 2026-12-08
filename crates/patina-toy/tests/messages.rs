//! The core's messages name a host's things in the host's words: on the toy a unit
//! is an `actor` and the host is the `toy`, never another host's nouns.

/// What the build of one script says, by code: each code's first message.
fn said(script: &str) -> Vec<(String, String)> {
    let Err(said) = patina_toy::build::build("game", &[("scripts/a.pta".into(), script.into())])
    else {
        panic!("builds:\n{script}");
    };
    said.iter()
        .map(|d| (d.code.to_string(), d.message.clone()))
        .collect()
}

#[test]
fn the_host_is_the_toy() {
    let said = said("actor Door {\n    var lock: toy.Nothing? = none\n}\n");
    assert!(
        said.contains(&("P0201".into(), "the toy has no type `Nothing`".into())),
        "{said:?}"
    );
}

#[test]
fn a_unit_is_an_actor() {
    let said = said("actor FooBar {}\n\nactor Foo_bar {}\n");
    assert!(
        said.contains(&(
            "P0415".into(),
            "`Foo_bar` and `FooBar` are one actor to the toy: both are `foo_bar` there".into()
        )),
        "{said:?}"
    );
}
