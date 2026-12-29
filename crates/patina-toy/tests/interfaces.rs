//! Interface format version 4 on the toy host: what Patina writes, what another
//! toolchain may write, and how `patina interface check` reads each
//! (`docs/reference/interfaces.md`).

mod support {
    // Each test target uses only some of the shared support.
    #[allow(dead_code)]
    pub mod toy;
}

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::{Db, check_interface};
use patina_sema::interface::{Interface, marks};
use patina_sema::limits::ModEventWaits;
use patina_toy::ToyHost;

fn backend() -> Arc<dyn HostBackend> {
    ToyHost.backend() as Arc<dyn HostBackend>
}

/// The interface the toy writes for mod `id` of `scripts`.
fn written(id: &str, scripts: &[(&str, &str)]) -> Interface {
    let mut db = Db::new(backend());
    for (path, text) in scripts {
        db.set_file(path, (*text).to_string());
    }
    db.interface(id)
}

/// The codes `check_interface` gives the section `data` of mod `belts`.
fn codes(data: &str) -> Vec<String> {
    check_interface(backend(), "deps/belts.pta", "belts", data.as_bytes())
        .into_iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

const BELTS: &str = "\
pub actor Belt {
    var speed = 2

    pub fn fast() -> int {
        return speed * 2
    }

    pub fn bump() {
        speed += 1
    }
}
";

#[test]
fn patina_writes_a_version_4_header_and_marks_as_syntax() {
    let iface = written("belts", &[("scripts/belts.pta", BELTS)]);
    let section = String::from_utf8(iface.to_section()).unwrap();
    let header = section.lines().next().unwrap();
    assert!(
        header.starts_with("patina-interface 4 producer=patina/")
            && header.ends_with(" edition=2026 ns=belts"),
        "{header}"
    );
    assert!(
        section.contains("@computes_only pub fn fast() -> int"),
        "{section}"
    );
    assert!(!section.contains("// computes only"), "{section}");
    let read = Interface::read_section("belts", section.as_bytes()).unwrap();
    assert!(read.producer.is_patina());
    assert_eq!(read.text, iface.text);
    assert!(codes(&section).is_empty(), "{:?}", codes(&section));
}

#[test]
fn only_version_4_is_read() {
    // Version 3 left a trait's kind for each dependent to work out (stage 41).
    let v3 = "patina-interface 3 producer=patina/0.4.0 edition=2026 ns=belts\npub actor Belt {\n    pub fn fast() -> int\n}\n";
    assert!(Interface::read_section("belts", v3.as_bytes()).is_err());
    assert_eq!(
        codes(v3),
        [
            "P0239 the interface's header can't be read: `3` is not an interface version this compiler reads (4)"
        ]
    );
}

#[test]
fn a_traits_default_is_marked_and_its_code_stays_home() {
    // A default runs in its trait's mod [stage 39]: the surface says a function has
    // one, and a dependent may leave it out, but carries none of its code.
    let shapes = "\
pub trait Shape {
    fn area() -> int
    fn twice() -> int => area() * 2
    fn quad() -> int {
        return twice() * 2
    }
    event grew(by: int)
}
";
    let iface = written("shapes", &[("scripts/shapes.pta", shapes)]);
    let section = String::from_utf8(iface.to_section()).unwrap();
    for line in [
        "    fn area() -> int\n",
        "    @default fn twice() -> int\n",
        "    @default fn quad() -> int\n",
        "    event grew(by: int)\n}",
    ] {
        assert!(section.contains(line), "{line:?} in {section}");
    }
    assert!(!section.contains("area() * 2"), "{section}");
    assert!(codes(&section).is_empty(), "{:?}", codes(&section));
}

#[test]
fn a_defaults_mistake_is_said_once() {
    // A default's code is its trait's, checked there and again as the trait's mod's
    // holders for a thing and for a value [stage 39]: a name it can't use is the one
    // P0435 at the name, not a P0203 from each holder beside it.
    let shapes = "pub trait Shape {
    fn area() -> int
    fn twice() -> int => size * 2
}
";
    let mut db = Db::new(backend());
    db.set_file("scripts/shapes.pta", shapes.to_string());
    let built = db.check("shapes", &ShapeLedger::default());
    let said: Vec<&str> = built
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert_eq!(said, ["P0435"], "{:#?}", built.diagnostics);
}

#[test]
fn a_unique_struct_stays_unique_on_the_surface() {
    // A dependent hands it over and never copies it, so its surface says what it is
    // [A6; stage 39]: the modifier is kept with its fields.
    let keys = "\
pub sole struct Key {
    id: int
}
";
    let iface = written("keys", &[("scripts/keys.pta", keys)]);
    let section = String::from_utf8(iface.to_section()).unwrap();
    assert!(
        section.contains("pub sole struct Key {\n    id: int\n}"),
        "{section}"
    );
    assert!(codes(&section).is_empty(), "{:?}", codes(&section));
}

const FOREIGN: &str = "patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts\n";

#[test]
fn another_toolchains_plain_interface_reads_clean() {
    let data = format!(
        "{FOREIGN}pub struct Speed {{\n    value: int\n}}\n\npub actor Belt {{\n    @computes_only pub fn fast() -> int\n    pub fn set(to: Speed)\n}}\n"
    );
    assert!(codes(&data).is_empty(), "{:?}", codes(&data));
    let read = Interface::read_section("belts", data.as_bytes()).unwrap();
    assert_eq!(read.producer.to_string(), "cargo-mod 0.3.1");
}

/// The codes of `body` under the foreign header, each with its message.
fn foreign(body: &str) -> Vec<String> {
    codes(&format!("{FOREIGN}{body}"))
}

fn has(found: &[String], code: &str) -> bool {
    found
        .iter()
        .any(|d| d.starts_with(code) && d.contains("cargo-mod 0.3.1"))
}

#[test]
fn another_toolchain_may_declare_a_unique_struct() {
    // Its side keeps the rule: a Rust mod's type is handed over, never copied
    // [stage 39].
    let found = foreign("pub sole struct Key {\n    id: int\n}\n");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn another_toolchains_pub_fn_may_not_name_a_private_type() {
    // What is public is public all the way down, whoever wrote the interface [X4].
    let found = foreign(
        "struct Secret {
    v: int
}

pub actor Belt {
    pub fn give() -> Secret
}
",
    );
    assert!(
        found
            .iter()
            .any(|d| d.starts_with("P0417") && d.contains("`Secret`")),
        "{found:?}"
    );
    let found = foreign(
        "pub struct Secret {
    v: int
}

pub actor Belt {
    pub fn give() -> Secret
}
",
    );
    assert!(found.is_empty(), "a `pub` struct crosses: {found:?}");
}

#[test]
fn another_toolchain_may_take_or_give_a_unique_struct() {
    let found = foreign(
        "pub struct Ticket {
    id: int
}

pub actor Belt {
    pub fn issue() -> [Ticket]
}
",
    );
    assert!(found.is_empty(), "a plain struct crosses: {found:?}");
    let found = foreign(
        "pub sole struct Key {
    id: int
}

pub struct Ring {
    keys: [Key]
}

pub actor Belt {
    pub fn cut() -> Ring?
}
",
    );
    assert!(found.is_empty(), "a unique struct crosses: {found:?}");
}

#[test]
fn another_toolchains_function_may_wait() {
    let found = foreign(
        "pub actor Belt {
    @waits pub fn settle()
}
",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// The errors a mod `door` gets that uses `belts` through the interface `body` under
/// the foreign header.
fn dependent(body: &str, script: &str) -> Vec<String> {
    dependent_on(backend(), body, script)
}

/// [`dependent`], on the host `host` makes.
fn dependent_on(host: Arc<dyn HostBackend>, body: &str, script: &str) -> Vec<String> {
    let data = format!("{FOREIGN}{body}");
    let mut db = Db::new(host);
    db.set_interfaces(vec![
        Interface::read_section("belts", data.as_bytes()).unwrap(),
    ]);
    db.set_file("scripts/door.pta", script.to_string());
    let built = db.check("door", &ShapeLedger::default());
    built
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

#[test]
fn a_call_of_another_toolchains_waiting_function_is_the_hosts_to_allow() {
    // The toy carries answers to paused calls between runs (stage 20), so the call
    // checks; a host that doesn't refuses it as it refuses a Patina mod's waiting
    // function, at the dependent's call.
    let (belts, door) = (
        "pub actor Belt {
    @waits pub fn settle()
}
",
        "actor Door {
    needs belt: Belt

    fn shut() {
        belt.settle()
    }
}
",
    );
    let found = dependent(belts, door);
    assert!(found.is_empty(), "{found:?}");
    let limited = support::toy::toy_without(&[support::toy::SIGNAL_LINES]);
    let found = dependent_on(limited, belts, door);
    assert!(
        found.len() == 1 && found[0].starts_with("P0980"),
        "{found:?}"
    );
}

#[test]
fn a_wait_for_another_mods_event_is_the_hosts_to_allow() {
    // The toy carries events between mods and answers between runs, so a wait for a
    // dependency's event checks, alone and as an arm of `wait first`; a host without
    // either refuses it at the event (P0981).
    let (belts, door) = (
        "pub actor Belt {
    pub event carried(load: int)
}
",
        "actor Door {
    needs belt: Belt
    var seen = 0

    fn watch() {
        seen += wait belt.carried
        let how = wait first {
            belt.carried => 1
            2s => 2
        }
    }
}
",
    );
    let found = dependent(belts, door);
    assert!(found.is_empty(), "{found:?}");
    for lines in [
        &[support::toy::SIGNAL_LINES][..],
        &[support::toy::EVENT_LINES, support::toy::FIRED_LINES],
    ] {
        let found = dependent_on(support::toy::toy_without(lines), belts, door);
        assert!(
            found.len() == 2 && found.iter().all(|f| f.starts_with("P0981")),
            "{found:?}"
        );
    }
    // A backend that doesn't say it builds the wait refuses it as not built,
    // whatever its host carries.
    let found = dependent_on(
        support::toy::toy_with_mod_event_waits(ModEventWaits::NotBuilt),
        belts,
        door,
    );
    assert!(
        found.len() == 2 && found.iter().all(|f| f.starts_with("P0820")),
        "{found:?}"
    );
}

#[test]
fn a_wait_for_another_mods_event_is_named_by_what_carries_it() {
    // The generic backend carries the event itself, under its name across mods; a
    // host that wakes a dependent's paused call on the raise (Manifold's engine)
    // has the wait name the raise as its raising mod keys it.
    let (belts, door) = (
        "pub actor Belt {
    pub event carried(load: int)
}
",
        "actor Door {
    needs belt: Belt
    var seen = 0

    fn watch() {
        seen += wait belt.carried
    }
}
",
    );
    for (how, name, not) in [
        (
            ModEventWaits::Sent,
            "belts::Belt.carried",
            "belts:belt.carried",
        ),
        (
            ModEventWaits::Raised,
            "belts:belt.carried",
            "belts::Belt.carried",
        ),
    ] {
        let data = format!("{FOREIGN}{belts}");
        let mut db = Db::new(support::toy::toy_with_mod_event_waits(how));
        db.set_interfaces(vec![
            Interface::read_section("belts", data.as_bytes()).unwrap(),
        ]);
        db.set_file("scripts/door.pta", door.to_string());
        db.set_keep_analysis(true);
        let built = db.check("door", &ShapeLedger::default());
        assert!(!built.has_errors(), "{how:?}: {:?}", built.diagnostics);
        let analysis = db.analysis().expect("the check's analysis");
        let bodies = format!("{:?}", analysis.bodies);
        assert!(
            bodies.contains(&format!("{name:?}")) && !bodies.contains(&format!("{not:?}")),
            "{how:?} waits for `{name}`"
        );
    }
}

#[test]
fn another_toolchains_unit_may_offer_a_trait_it_keeps_whole() {
    let fast = "pub trait Fast {
    fn fast() -> int
    fn label() -> string
}

";
    let whole = format!(
        "{fast}pub actor Belt: Fast {{
    pub fn fast() -> int
    pub fn label() -> string
}}
"
    );
    assert!(foreign(&whole).is_empty(), "{:?}", foreign(&whole));
    // Its functions are checked as a Patina mod's offer is.
    let wrong = format!(
        "{fast}pub actor Belt: Fast {{
    pub fn fast(by: int) -> int
    pub fn label() -> string
}}
"
    );
    let found = foreign(&wrong);
    assert!(found.iter().any(|d| d.starts_with("P0426")), "{found:?}");
}

#[test]
fn another_toolchains_unit_may_leave_a_function_to_its_traits_default() {
    // The trait is a Patina mod's, whose default runs in that mod, whoever offers
    // the trait [stage 39].
    let shapes = Interface::read_section(
        "shapes",
        b"patina-interface 4 producer=patina/0.1.0 edition=2026 ns=shapes
pub trait Fast {
    fn fast() -> int
    @default fn label() -> string
}
",
    )
    .unwrap();
    let belts = format!(
        "{FOREIGN}pub actor Belt: Fast {{
    pub fn fast() -> int
}}
"
    );
    let mut db = Db::new(backend());
    db.set_interfaces(vec![
        shapes,
        Interface::read_section("belts", belts.as_bytes()).unwrap(),
    ]);
    db.set_file(
        "scripts/door.pta",
        "actor Door {
    var n = 0
}
"
        .into(),
    );
    let built = db.check("door", &ShapeLedger::default());
    let found: Vec<String> = built
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn another_toolchains_struct_may_offer_a_trait() {
    let found = foreign(
        "pub value trait Fast {
    fn fast() -> int
}

pub struct Speed: Fast {
    value: int
}
",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// A struct offers only a value trait, whoever declared it: the interface says the
/// trait's kind, and every dependent reads it so (stage 41).
#[test]
fn another_toolchains_struct_may_not_offer_a_trait_of_things() {
    let found = foreign(
        "pub trait Fast {
    fn fast() -> int
}

pub struct Speed: Fast {
    value: int
}
",
    );
    assert!(
        found.iter().any(|d| d
            == "P0436 `Speed` can't offer `Fast`: it is a trait of things, which units offer, and a struct is a value"),
        "{found:?}"
    );
}

#[test]
fn a_mark_no_one_declares_is_refused_whoever_wrote_it() {
    let found = foreign("pub actor Belt {\n    @shiny pub fn fast() -> int\n}\n");
    assert!(has(&found, "P0238"), "{found:?}");
    let patina = codes(
        "patina-interface 4 producer=patina/0.1.0 edition=2026 ns=belts\npub actor Belt {\n    @shiny pub fn fast() -> int\n}\n",
    );
    assert!(patina.iter().any(|d| d.starts_with("P0238")), "{patina:?}");
}

#[test]
fn another_toolchains_interface_holds_no_code() {
    let found =
        foreign("pub actor Belt {\n    pub fn fast() -> int {\n        return 2\n    }\n}\n");
    assert!(has(&found, "P0239"), "{found:?}");
}

#[test]
fn patina_writes_what_another_toolchain_may() {
    let data = "patina-interface 4 producer=patina/0.1.0 edition=2026 ns=belts\npub sole struct Key {\n    id: int\n}\n\npub actor Belt {\n    @waits pub fn settle()\n}\n";
    assert!(codes(data).is_empty(), "{:?}", codes(data));
}

#[test]
fn a_header_that_cant_be_read_is_p0239() {
    for bad in [
        "patina-interface 4 producer=cargo-mod/0.3.1 ns=belts\n",
        "patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts ns=belts\n",
        "patina-interface 4 producer=cargo-mod/0.3.1 edition=1999 ns=belts\n",
        "patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts colour=red\n",
        "patina-interface 5 producer=cargo-mod/0.3.1 edition=2026 ns=belts\n",
        "interface 2\n",
    ] {
        let found = codes(bad);
        assert!(
            found.len() == 1 && found[0].starts_with("P0239"),
            "{bad}: {found:?}"
        );
    }
}

#[test]
fn a_dependency_with_no_interface_fails_only_its_uses() {
    let mut db = Db::new(backend());
    db.set_interfaces(vec![Interface::missing(
        "belts",
        "it was built before interfaces were",
    )]);
    db.set_file(
        "scripts/main.pta",
        "actor Main {\n    var n = 0\n\n    fn speed(b: belts.Belt) -> int {\n        return 1\n    }\n\n    on start {\n        if mod belts {\n            n = 1\n        }\n    }\n}\n"
            .into(),
    );
    let built = db.check("main", &ShapeLedger::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    let codes: Vec<&str> = errors.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["P0233"], "{errors:?}");
    assert!(errors[0].message.contains("`belts`"));
}

#[test]
fn marks_read_back_from_a_line() {
    let (marks, rest) = marks::split_line("    @computes_only @key(belts:belt) pub fn f()");
    assert_eq!(marks, ["computes_only", "key(belts:belt)"]);
    assert_eq!(rest, "pub fn f()");
    assert_eq!(
        marks::normalize("pub actor A {\n    @reads(a) @changes()\n    pub fn f()\n}\n"),
        "pub actor A {\n    @reads(a) @changes() pub fn f()\n}\n"
    );
}

#[test]
fn the_reference_pages_interfaces_read_clean() {
    let page = include_str!("../../../docs/reference/interfaces.md");
    let mut found = 0;
    for block in page.split("```text\n").skip(1) {
        let block = block.split("```").next().unwrap();
        if !block.starts_with("patina-interface 4 ") || !block.contains("\npub ") {
            continue;
        }
        found += 1;
        assert!(codes(block).is_empty(), "{block}\n{:?}", codes(block));
    }
    assert_eq!(found, 2);
}

#[test]
fn grading_reads_an_interface_without_what_its_functions_read_and_change() {
    let text = "pub actor A {\n    @reads(a) @changes()\n    @computes_only pub fn f()\n    @reads(b) @waits pub fn g()\n}\n";
    assert_eq!(
        marks::without(text, &[marks::READS, marks::CHANGES]),
        "pub actor A {\n    @computes_only pub fn f()\n    @waits pub fn g()\n}\n"
    );
}

/// Another toolchain's offers are checked alone: a dependent's own struct offering
/// its own trait is checked with the dependent's code, its functions found (stage
/// 39).
#[test]
fn another_toolchains_offers_are_checked_without_a_dependents_structs() {
    let found = dependent(
        "pub value trait Fast {
    fn fast() -> int
}

pub struct Speed: Fast {
    value: int
}
",
        "pub value trait Glows {
    fn glow() -> int
}

pub struct Lamp: Glows {
    lux: int

    fn glow() -> int => lux
}

actor Door {
    fn shine(l: Glows) -> int => l.glow()
    fn go() -> int => shine(Lamp(lux: 2))
}
",
    );
    assert!(found.is_empty(), "{found:?}");
}

/// A trait's event is heard on whatever offers the trait, its thing first and
/// written without a type: the trait's name is a value where a struct offers it
/// (stage 39).
#[test]
fn a_traits_event_is_heard_with_its_thing_untyped() {
    let fast = "pub value trait Fast {
    fn fast() -> int
    event sped(by: int)
}

pub struct Speed: Fast {
    value: int
}
";
    let heard = dependent(
        fast,
        "actor Door {
    var sped = 0
    on Fast.sped(thing, by: int) {
        sped += by
    }
}
",
    );
    assert!(heard.is_empty(), "{heard:?}");
    let typed = dependent(
        fast,
        "actor Door {
    var sped = 0
    on Fast.sped(thing: Fast, by: int) {
        sped += by
    }
}
",
    );
    assert_eq!(
        typed,
        ["P0503 `Fast.sped`'s thing is a thing offering `Fast`, so it can't be a value of `Fast`"]
    );
}

#[test]
fn another_toolchains_interface_is_told_all_that_is_wrong_in_it() {
    // What Patina's own build refuses, no build refused here.
    let said = |body: &str, code: &str, what: &str| {
        let found = foreign(body);
        assert!(
            matches!(&found[..], [one] if one.starts_with(code) && one.contains(what)),
            "{body}: {found:?}"
        );
    };
    said(
        "pub enum E {\n    a\n}\n\npub enum E {\n    b\n}\n",
        "P0404",
        "`E` is declared twice",
    );
    said(
        "pub enum E {\n    a\n}\n\npub struct E {\n    x: int\n}\n",
        "P0404",
        "`E` is declared twice",
    );
    said(
        "pub actor E {}\n\npub actor E {}\n",
        "P0404",
        "`E` is declared twice",
    );
    said(
        "pub struct S {\n    x: int\n    x: int\n}\n",
        "P0402",
        "`x`",
    );
    said("pub struct R {\n    r: R?\n}\n", "P0201", "hold itself");
    said("pub type A = B\npub type B = A\n", "P0201", "names itself");
    said("pub type S = Nope\n", "P0201", "`Nope`");
    said("pub struct S {\n    h: Nope\n}\n", "P0201", "`Nope`");
    said("pub trait S {\n    fn f(h: Nope)\n}\n", "P0201", "`Nope`");
    said("pub struct S: Nope {\n    x: int\n}\n", "P0421", "`Nope`");
}

#[test]
fn a_public_declaration_names_no_private_type_wherever_it_names_one() {
    let kept = "enum Mood {\n    glad\n}\n\n";
    for public in [
        "pub struct S {\n    m: Mood\n}\n",
        "pub enum S {\n    s(m: Mood)\n}\n",
        "pub type S = Mood\n",
        "pub trait S {\n    fn f() -> Mood\n}\n",
        "pub trait S {\n    fn f() -> int fails Mood\n}\n",
        "pub trait S {\n    event rang(m: Mood)\n}\n",
    ] {
        let text = format!("{kept}{public}");
        let refused = |found: &[String]| matches!(found, [one] if one.starts_with("P0417") && one.contains("`Mood`"));
        // Another toolchain's, and a mod of Patina's own.
        assert!(refused(&foreign(&text)), "{public}: {:?}", foreign(&text));
        let own = dependent("", &text);
        assert!(refused(&own), "{public}: {own:?}");
    }
}

#[test]
fn an_optional_mods_names_are_there_only_inside_if_mod() {
    let errors = |script: &str| {
        let data = format!("{FOREIGN}pub struct Plate {{\n    size: int\n}}\n");
        let mut db = Db::new(backend());
        db.set_interfaces(vec![
            Interface::read_section("belts", data.as_bytes()).unwrap(),
        ]);
        db.set_optional_deps(["belts".to_string()].into());
        db.set_file("scripts/door.pta", script.to_string());
        let checked = db.check("door", &ShapeLedger::default());
        let found = checked.diagnostics.iter().filter(|d| d.is_error());
        found.map(|d| d.code.to_string()).collect::<Vec<_>>()
    };
    let used = |import: &str, name: &str, test: &str| {
        format!(
            "{import}\nactor Door {{\n    on start {{\n        if {test} {{\n            let p = {name}(size: 1)\n            print(\"{{p.size}}\")\n        }}\n    }}\n}}\n"
        )
    };
    // Named by its own name, by an import's, and by what an `extend` adds to.
    assert_eq!(errors(&used("", "Plate", "mod belts")), [""; 0]);
    assert_eq!(errors(&used("", "Plate", "true")), ["P0621"]);
    let import = "import belts.Plate as Slab";
    assert_eq!(errors(&used(import, "Slab", "mod belts")), [""; 0]);
    assert_eq!(errors(&used(import, "Slab", "true")), ["P0621"]);
    assert_eq!(errors(&used(import, "Plate", "true")), ["P0621"]);
    let extend = "extend Plate {\n    fn twice() -> int => self.size * 2\n}\n";
    assert_eq!(errors(extend), ["P0621"]);
    assert_eq!(
        errors(&format!("{extend}{}", used("", "Plate", "true"))),
        ["P0621", "P0621"]
    );
}

#[test]
fn a_mods_id_is_a_name() {
    // Its files are named by it, so it can't be a path.
    assert!(patina_toy::mods::parse("// mod base-lamps_2\n").is_ok());
    for id in ["../lamps", "a/b", "C:x", "a.b"] {
        let e = patina_toy::mods::parse(&format!("// mod {id}\n")).unwrap_err();
        assert!(e.contains("can't be a mod's id"), "{id}: {e}");
    }
}

/// The interface mod `mid` writes, which gives a type of `base` under a name of its own.
fn over_base() -> (Interface, Interface) {
    let base = written(
        "base",
        &[("scripts/a.pta", "pub struct P {\n    x: int\n}\n")],
    );
    let mut db = Db::new(backend());
    db.set_interfaces(vec![base.clone()]);
    let mid = "import base.P as Q

pub struct Pair {
    of: [Q]
}

pub actor Mid {
    pub fn mk() -> Q => Q(x: 4)
}
";
    db.set_file("scripts/a.pta", mid.to_string());
    (base, db.interface("mid"))
}

/// The errors a mod with one actor gets that depends on `deps`.
fn errors_over(deps: Vec<Interface>) -> Vec<String> {
    let mut db = Db::new(backend());
    db.set_interfaces(deps);
    let app = "actor App {
    needs m: Mid

    fn go() -> int => 3
}
";
    db.set_file("scripts/a.pta", app.to_string());
    (db.check("app", &ShapeLedger::default()).diagnostics.iter())
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

#[test]
fn an_interface_names_another_mods_type_by_its_mod() {
    let (_, mid) = over_base();
    assert!(mid.text.contains("of: [base.P]"), "{}", mid.text);
    assert!(mid.text.contains("pub fn mk() -> base.P"), "{}", mid.text);
}

#[test]
fn a_type_of_a_mod_the_dependent_doesnt_list_is_said_once() {
    let (base, mid) = over_base();
    assert_eq!(errors_over(vec![base, mid.clone()]), Vec::<String>::new());
    assert_eq!(
        errors_over(vec![mid]),
        ["P0608 `mid`'s `Pair` names a type of `base`, and this mod doesn't depend on `base`"]
    );
}

#[test]
fn an_interface_that_doesnt_read_is_said_in_its_file() {
    let data = "patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=chimes\npub actor Bell {\n    @computes_only pub fn ring() ->[[[[[[1]]]]]] int\n}\n";
    let mut db = Db::new(backend());
    db.set_interfaces(vec![
        Interface::read_section("chimes", data.as_bytes()).unwrap(),
    ]);
    let script = "actor Yard {\n    needs bell: chimes.Bell\n    on start {\n        print(\"{bell.ring().count}\")\n    }\n}\n";
    db.set_file("scripts/yard.pta", script.to_string());
    let built = db.build("yard", &ShapeLedger::default());
    let first = built.diagnostics.iter().find(|d| d.is_error()).unwrap();
    assert_eq!(first.code, "P0101", "{first:?}");
    assert_eq!(first.file, "deps/chimes.pta");
}

/// A `pub` struct's field of the host's data script type is a function its data names:
/// a dependent reads the surface that holds one, a list of them too.
#[test]
fn a_surfaces_struct_holds_the_hosts_data_script_type() {
    let host = || -> Arc<dyn HostBackend> {
        let json = patina_toy::HOST_JSON.replace(
            "\"handles\": { \"Spot\": \"carrier\" },",
            "\"handles\": { \"Spot\": \"carrier\" }, \"script\": { \"name\": \"Rule\", \"takes\": \"Spot\" },",
        );
        assert_ne!(json, patina_toy::HOST_JSON);
        let wit = patina_host::WitSources {
            packages: vec![(
                "toy".into(),
                vec![("toy/toy.wit".into(), patina_toy::WIT.into())],
            )],
        };
        let bundle = patina_host::HostBundle::from_texts(&json, None, None, wit).unwrap();
        let prelude = ToyHost.prelude_source();
        let made = patina_link::generic::GenericBackend::new("toy", bundle, prelude);
        Arc::new(made.unwrap())
    };
    let pack = "pub struct Check {
    ready: Rule
    n: int
}

pub actor Belt {
    pub fn n(c: Check) -> int => c.n
}
";
    let mut db = Db::new(host());
    db.set_file("scripts/belts.pta", pack.to_string());
    let built = db.check("belts", &ShapeLedger::default());
    assert!(!built.diagnostics.iter().any(|d| d.is_error()));
    let belts = db.interface("belts");
    let door = "actor Door {
    var n = 0
}
";
    let mut db = Db::new(host());
    db.set_interfaces(vec![belts]);
    db.set_file("scripts/door.pta", door.to_string());
    let built = db.check("door", &ShapeLedger::default());
    let said: Vec<_> = built.diagnostics.iter().map(|d| &d.message).collect();
    assert!(said.is_empty(), "{said:?}");
    // What else such a struct names is still read, and is what is wrong with it.
    let odd = "pub struct Check {
    ready: Rule
    n: Missing
}
";
    assert_eq!(
        dependent_on(host(), odd, door),
        ["P0201 there is no type `Missing`"]
    );
}
