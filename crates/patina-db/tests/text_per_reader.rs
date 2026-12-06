//! `text` for each reader (C11; screens-text-1 I2, `specs/screens-text-1.md`). Against
//! Manifold's real host bundle; without an engine it fails
//! (`review_driver_support/engine.rs`).
//!
//! - A text value is the engine's message: a literal's key is a hash of its words,
//!   and a `{…}` an argument of its kind, named for what it shows.
//! - The build writes the mod's catalog, `locales/en/patina-text.ftl`, one message
//!   for each text its scripts write; words for the log (`print`) are not in it.
//! - A float and a time are written for the reader; text doesn't go into a `string`.
//! - A quantity is its number written for the reader, then its unit as the language
//!   writes it, never converted; a bool never goes into text (P0328); a time of day
//!   is `HH:MM` for every reader (C11 and A8, the owner's decisions of 2026-12-04).
//! - An action (`{@game:grapple}`) is the engine's `Action` argument: the reader's own
//!   binding [P1].

mod review_backend_support;

use review_backend_support::*;

/// The errors of a build of `src`, by code (each said, should a test fail).
fn errors(src: &str) -> Vec<&'static str> {
    let backend = backend().expect("an engine");
    let b = build(&backend, &[("mod.pta", src)]);
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            d.code
        })
        .collect()
}

/// The catalog a build of `src` writes, if any.
fn catalog(src: &str) -> Option<String> {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("mod.pta", src)]));
    l.data_files
        .iter()
        .find(|(p, _)| p == "locales/en/patina-text.ftl")
        .map(|(_, t)| t.clone())
}

const TELLER: &str = "component Teller {
    var count = 0

    on use(player: Player) {
        let petals = 3
        let reach = 2.5
        let wait_for = 90s
        player.tell(\"Welcome back\")
        player.tell(\"{petals} petals, {reach} metres, back in {wait_for}\")
        world.tell(\"Welcome back\")
        print(\"told {petals}\")
        count += 1
    }
}
";

#[test]
fn text_is_its_message_and_the_build_writes_its_catalog() {
    assert_eq!(errors(TELLER), Vec::<&str>::new());
    let cat = catalog(TELLER).expect("a catalog");
    eprintln!("{cat}");
    let lines: Vec<&str> = cat
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect();
    // The same words twice are one message; the log's words are none.
    assert_eq!(lines.len(), 2, "{cat}");
    assert!(
        lines.iter().any(|l| l.ends_with(" = Welcome back")),
        "{cat}"
    );
    assert!(
        lines.iter().any(|l| l
            .ends_with(" = { $petals } petals, { $reach } metres, back in { $wait_for }")),
        "{cat}"
    );
    assert!(lines.iter().all(|l| l.starts_with("text-t")), "{cat}");
    assert!(!cat.contains("told"), "{cat}");
    // A message's key is in the module, its words are not.
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("mod.pta", TELLER)]));
    let key = lines[0].split(" = ").next().unwrap().replace('-', ".");
    let data: Vec<u8> = l.pir.data.iter().flatten().copied().collect();
    let has = |needle: &[u8]| data.windows(needle.len()).any(|w| w == needle);
    assert!(
        has(format!("game.{key}").as_bytes()),
        "the key is the module's"
    );
    assert!(!has(b"Welcome back"), "the words are the catalog's");
}

#[test]
fn a_mod_with_no_text_writes_no_catalog() {
    let src = "component Quiet {\n    var n = 0\n\n    on use(player: Player) {\n        n += 1\n    }\n}\n";
    assert_eq!(errors(src), Vec::<&str>::new());
    assert_eq!(catalog(src), None);
}

#[test]
fn floats_and_times_are_written_for_the_reader() {
    let line = |s: &str| {
        format!("component Teller {{\n    on use(player: Player) {{\n        {s}\n    }}\n}}\n")
    };
    assert_eq!(
        errors(&line("let x = 1.5\n        player.tell(\"{x} left\")")),
        Vec::<&str>::new()
    );
    assert_eq!(
        errors(&line("let t = 3s\n        player.tell(\"{t} left\")")),
        Vec::<&str>::new()
    );
    // A distance is its number and its unit (below); in a string it is words the
    // same for every reader, so it is made a number first.
    assert_eq!(
        errors(&line("let d = 3m\n        player.tell(\"{d} away\")")),
        Vec::<&str>::new()
    );
    assert_eq!(
        errors(&line(
            "let d = 3m\n        let s: string = \"{d} away\"\n        print(s)"
        )),
        ["P0328"]
    );
    // Text is each reader's words: it doesn't go into a string.
    assert_eq!(
        errors(&line(
            "let t: text = \"hi\"\n        let s: string = \"{t}\"\n        print(s)"
        )),
        ["P0328"]
    );
}

/// P1: "`{@game:grapple}` in text shows the player's own binding". The action is an
/// argument of the engine's `Action` kind, written on the reader's machine, never
/// its key as words.
#[test]
fn an_action_in_text_is_the_readers_binding() {
    let src = "component Teacher {
    var told = 0

    on use(player: Player) {
        player.tell(\"Press {@game:grapple} to swing\")
        let hook = @game:cast
        player.tell(\"Then {hook} to throw\")
        told += 1
    }
}
";
    assert_eq!(errors(src), Vec::<&str>::new());
    let cat = catalog(src).expect("a catalog");
    let lines: Vec<&str> = cat
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .collect();
    // A value with no name of its own is `v1`; a local's is its name.
    assert!(
        lines
            .iter()
            .any(|l| l.ends_with(" = Press { $v1 } to swing")),
        "{cat}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.ends_with(" = Then { $hook } to throw")),
        "{cat}"
    );
    // Each argument's head names the engine's `Action` case, not `Str`.
    let backend = backend().expect("an engine");
    let form = backend.text_form(MOD).expect("text for each reader");
    assert!(form.action.is_some(), "the host has an action type");
    assert_ne!(form.cases.action, form.cases.string);
    let l = linked(build(&backend, &[("mod.pta", src)]));
    let has = |needle: &[u8]| {
        l.pir
            .data
            .iter()
            .any(|d| d.windows(needle.len()).any(|w| w == needle))
    };
    for name in ["v1", "hook"] {
        assert!(
            has(&patina_ir::text::arg_head(name, form.cases.action)),
            "`{name}` is an action's argument"
        );
        assert!(
            !has(&patina_ir::text::arg_head(name, form.cases.string)),
            "`{name}` is not words"
        );
    }
}

/// C11, the owner's decision of 2026-12-04: a quantity reads as its number in the
/// reader's own way of writing numbers, then the unit, never converted. The number
/// is the engine's float argument; the unit is the message's own words, after it.
#[test]
fn a_quantity_reads_as_its_number_then_its_unit() {
    let src = "component Ranger {
    var told = 0

    on use(player: Player) {
        let far = 12.5m
        let pace = 4m/s
        let fall = 9.8m/s/s
        let beat = 2/s
        player.tell(\"{far} away at {pace}\")
        player.tell(\"falls at {fall}, beats {beat}\")
        player.tell(\"{far / 1cm} cm\")
        told += 1
    }
}
";
    assert_eq!(errors(src), Vec::<&str>::new());
    let cat = catalog(src).expect("a catalog");
    eprintln!("{cat}");
    assert!(
        cat.contains(" = { $far } m away at { $pace } m/s\n"),
        "{cat}"
    );
    assert!(
        cat.contains(" = falls at { $fall } m/s², beats { $beat }/s\n"),
        "{cat}"
    );
    // Another unit is the mod's to write: the number divided by it, then its words.
    assert!(cat.contains(" = { $v1 } cm\n"), "{cat}");
}

/// C11, the owner's decision of 2026-12-04: a bool is never shown in text. P0328
/// says so, and that the words are the mod's to choose.
#[test]
fn a_bool_never_goes_into_text() {
    let backend = backend().expect("an engine");
    let src = "component Lamp {
    var lit = false

    on use(player: Player) {
        lit = !lit
        player.tell(\"Lamp lit: {lit}\")
    }
}
";
    let b = build(&backend, &[("mod.pta", src)]);
    let d = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("refused");
    assert_eq!(d.code, "P0328");
    let help = d.help.clone().unwrap_or_default();
    assert!(help.contains("never shown in text"), "{help}");
    assert!(help.contains("2026-12-04"), "{help}");
    assert!(help.contains("if x {"), "{help}");
}

/// A8, the owner's decision of 2026-12-04: a time of day in text is `HH:MM`, 24-hour,
/// for every reader. The compiled code writes it (lang_core_3's
/// `a_moment_and_a_time_of_day_stand_in_text`) and it crosses as the message's words,
/// a string argument: the same on every machine.
#[test]
fn a_time_of_day_in_text_is_the_same_for_every_reader() {
    let src = "component Bell {
    var rung = 0

    on use(player: Player) {
        let at = world.clock.now
        player.tell(\"The bell rang at {at}\")
        rung += 1
    }
}
";
    assert_eq!(errors(src), Vec::<&str>::new());
    let cat = catalog(src).expect("a catalog");
    assert!(cat.contains(" = The bell rang at { $at }\n"), "{cat}");
}
