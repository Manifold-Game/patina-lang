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

/// What the build of `script` says of values that might not carry a unit (P0212):
/// each message and its help, joined.
fn told(script: &str) -> Vec<String> {
    let Err(said) = patina_toy::build::build("game", &[("scripts/a.pta".into(), script.into())])
    else {
        panic!("builds:\n{script}");
    };
    said.iter()
        .filter(|d| d.code == "P0212")
        .map(|d| {
            format!(
                "{} {} {}",
                d.code,
                d.message,
                d.help.as_deref().unwrap_or("")
            )
        })
        .collect()
}

/// A value that might not carry the actor its code uses (P0212) is said in the
/// core's neutral words where the toy names no phrase of its own, never another
/// host's things.
#[test]
fn a_value_that_might_lack_an_actor_is_said_neutrally() {
    let told = told(
        "actor Bell {
    pub fn ring() -> int => 1
}

actor Lamp {}

actor Ringer {
    fn one(s: Spot) -> int => s.Bell.ring()

    on start {
        if let x = world.all(Lamp).first {
            print(\"{x.Bell.ring()}\")
        }
    }
}
",
    );
    let has = |want: &str| told.iter().any(|t| t.contains(want));
    assert!(
        has("`x` might be an entity without one, which can't take bell."),
        "{told:?}"
    );
    assert!(
        has("Add `with Bell` so this only runs for an entity that has one."),
        "{told:?}"
    );
}

/// The errors of mod `door`, `script`, built against mod `belts`, whose own
/// `Belt` is a `pub actor` as `door` has an actor `Belt` of its own: all but the
/// toy's refusal of a call onto another spot's actor (P0984), which runs a unit's
/// code on its own spot alone.
fn against_belts(script: &str) -> Vec<String> {
    use std::sync::Arc;
    let host = patina_toy::ToyHost.backend() as Arc<dyn patina_backend::HostBackend>;
    let mut belts = patina_db::Db::new(host.clone());
    belts.set_file(
        "scripts/belts.pta",
        "pub actor Belt {\n    pub fn fast() -> int => 2\n}\n".to_string(),
    );
    let surface = belts.interface("belts");
    let mut db = patina_db::Db::new(host);
    db.set_interfaces(vec![surface]);
    db.set_file("scripts/door.pta", script.to_string());
    let built = db.check("door", &Default::default());
    (built.diagnostics.iter())
        .filter(|d| d.is_error() && d.code != "P0984")
        .map(|d| {
            format!(
                "{} {} {}",
                d.code,
                d.message,
                d.help.as_deref().unwrap_or("")
            )
        })
        .collect()
}

/// A `with` that names a dependency's actor by its mod (`with belts.Belt`) is used
/// by that name, as a `with` of a bare name is: the bare name is the mod's own
/// actor, and P0212 says which one the `with` names.
#[test]
fn a_with_of_another_mods_actor_is_used_by_the_name_it_names() {
    let door = |reach: &str| {
        format!(
            "actor Belt {{
    pub fn fast() -> int => 1
}}

actor Door {{
    fn sum() -> int {{
        var n = 0
        for s in world.all(belts.Belt) {{
            if let b: Spot with belts.Belt = s {{
                n += b.{reach}.fast()
            }}
        }}
        return n
    }}
}}
"
        )
    };
    let found = against_belts(&door("belts.Belt"));
    assert!(found.is_empty(), "{found:?}");
    let found = against_belts(&door("Belt"));
    assert!(
        found.len() == 1
            && found[0].starts_with(
                "P0212 `b` has `belts.Belt`, which is not `Belt`: two actors share the name"
            )
            && found[0].contains("Write `b.belts.Belt` for the one the `with` names"),
        "{found:?}"
    );
}
