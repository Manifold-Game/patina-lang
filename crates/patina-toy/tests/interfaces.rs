//! Interface format version 2 on the toy host: what Patina writes, what another
//! toolchain may write, and how `patina interface check` reads each
//! (`docs/reference/interfaces.md`).

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::{Db, check_interface};
use patina_sema::interface::{Interface, marks};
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
fn patina_writes_a_version_2_header_and_marks_as_syntax() {
    let iface = written("belts", &[("scripts/belts.pta", BELTS)]);
    let section = String::from_utf8(iface.to_section()).unwrap();
    let header = section.lines().next().unwrap();
    assert!(
        header.starts_with("patina-interface 2 producer=patina/")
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
fn version_1_sections_are_still_read_with_their_marks_upgraded() {
    let v1 =
        "patina-interface 1 -\npub actor Belt {\n    pub fn fast() -> int // computes only\n}\n";
    let read = Interface::read_section("belts", v1.as_bytes()).unwrap();
    assert!(read.producer.is_patina());
    assert_eq!(
        read.text,
        "pub actor Belt {\n    @computes_only pub fn fast() -> int\n}\n"
    );
    assert!(codes(v1).is_empty(), "{:?}", codes(v1));
}

const FOREIGN: &str = "patina-interface 2 producer=cargo-mod/0.3.1 edition=2026 ns=belts\n";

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
fn another_toolchain_may_not_declare_a_unique_struct() {
    let found = foreign("pub sole struct Key {\n    id: int\n}\n");
    assert!(has(&found, "P0235"), "{found:?}");
}

#[test]
fn another_toolchain_may_not_declare_a_function_that_waits() {
    let found = foreign("pub actor Belt {\n    @waits pub fn settle()\n}\n");
    assert!(has(&found, "P0236"), "{found:?}");
}

#[test]
fn another_toolchain_may_not_offer_a_trait() {
    let found = foreign(
        "pub trait Fast {\n    fn fast() -> int\n}\n\npub actor Belt: Fast {\n    pub fn fast() -> int\n}\n",
    );
    assert!(has(&found, "P0237"), "{found:?}");
}

#[test]
fn a_mark_no_one_declares_is_refused_whoever_wrote_it() {
    let found = foreign("pub actor Belt {\n    @shiny pub fn fast() -> int\n}\n");
    assert!(has(&found, "P0238"), "{found:?}");
    let patina = codes(
        "patina-interface 2 producer=patina/0.1.0 edition=2026 ns=belts\npub actor Belt {\n    @shiny pub fn fast() -> int\n}\n",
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
fn patina_may_write_what_another_toolchain_may_not() {
    let data = "patina-interface 2 producer=patina/0.1.0 edition=2026 ns=belts\npub sole struct Key {\n    id: int\n}\n\npub actor Belt {\n    @waits pub fn settle()\n}\n";
    assert!(codes(data).is_empty(), "{:?}", codes(data));
}

#[test]
fn a_header_that_cant_be_read_is_p0239() {
    for bad in [
        "patina-interface 2 producer=cargo-mod/0.3.1 ns=belts\n",
        "patina-interface 2 producer=cargo-mod/0.3.1 edition=2026 ns=belts ns=belts\n",
        "patina-interface 2 producer=cargo-mod/0.3.1 edition=1999 ns=belts\n",
        "patina-interface 2 producer=cargo-mod/0.3.1 edition=2026 ns=belts colour=red\n",
        "patina-interface 3 producer=cargo-mod/0.3.1 edition=2026 ns=belts\n",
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
    assert_eq!(
        marks::upgrade_v1(
            "pub actor A {\n    // key ns:a\n    // reads nothing; changes b\n    pub fn f() // waits // predicted\n}\n"
        ),
        "@key(ns:a) pub actor A {\n    @reads() @changes(b)\n    @waits @predicted pub fn f()\n}\n"
    );
}

#[test]
fn the_reference_pages_interfaces_read_clean() {
    let page = include_str!("../../../docs/reference/interfaces.md");
    let mut found = 0;
    for block in page.split("```text\n").skip(1) {
        let block = block.split("```").next().unwrap();
        if !block.starts_with("patina-interface 2 ") || !block.contains("\npub ") {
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
