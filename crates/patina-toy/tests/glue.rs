//! A glue mod offers a trait for a dependency's unit once (P0402), in one `extend` or
//! across several, in one file or in two; another unit or another trait is no clash.
//! What the offer does when it runs is `conformance/mods/glue*.pta`.

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::Db;
use patina_sema::interface::Interface;
use patina_toy::ToyHost;

fn backend() -> Arc<dyn HostBackend> {
    ToyHost.backend() as Arc<dyn HostBackend>
}

/// The interface the toy writes for mod `id` of one script.
fn written(id: &str, script: &str) -> Interface {
    let mut db = Db::new(backend());
    db.set_file("scripts/a.pta", script.to_string());
    let built = db.check(id, &ShapeLedger::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{id} builds: {errors:?}");
    db.interface(id)
}

/// Each error the glue mod `wicks` of `files` gets: its code and message.
fn errors(files: &[(&str, &str)]) -> Vec<String> {
    let mut db = Db::new(backend());
    db.set_interfaces(vec![
        written(
            "lights",
            "pub trait Glows {
    fn brightness() -> int => 5
    fn warmth() -> int => 7
}

pub trait Dims {
    fn dim() -> int => 1
}
",
        ),
        written(
            "candles",
            "pub actor Candle {
    pub var wax = 3
}

pub actor Torch {
    pub var pitch = 9
}
",
        ),
    ]);
    for (path, text) in files {
        db.set_file(path, text.to_string());
    }
    db.check("wicks", &ShapeLedger::default())
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

const BRIGHT: &str = "extend candles.Candle: Glows {
    fn brightness() -> int => 100
}
";
const WARM: &str = "extend candles.Candle: Glows {
    fn warmth() -> int => 200
}
";
const TWICE: &str = "P0402 this mod already offers `Glows` for `Candle`";

#[test]
fn a_second_extend_offering_the_same_trait_is_refused() {
    let one_file = format!("{BRIGHT}\n{WARM}");
    assert_eq!(errors(&[("scripts/a.pta", &one_file)]), [TWICE]);
    assert_eq!(
        errors(&[("scripts/a.pta", BRIGHT), ("scripts/b.pta", WARM)]),
        [TWICE]
    );
}

#[test]
fn a_trait_named_twice_in_one_extend_is_refused() {
    let text = "extend candles.Candle: Glows, Glows {
    fn brightness() -> int => 100
}
";
    assert_eq!(errors(&[("scripts/a.pta", text)]), [TWICE]);
}

#[test]
fn other_units_and_other_traits_are_no_clash() {
    let text = format!(
        "{BRIGHT}
extend candles.Torch: Glows {{
    fn brightness() -> int => 50
}}

extend candles.Candle: Dims {{
    fn dim() -> int => 2
}}
"
    );
    assert_eq!(errors(&[("scripts/a.pta", &text)]), Vec::<String>::new());
}

#[test]
fn functions_added_with_no_trait_are_refused() {
    let plain = "extend candles.Candle {
    fn bright() -> int => self.wax * 10
}
";
    assert_eq!(
        errors(&[("scripts/a.pta", plain)]),
        [
            "P0424 `Candle` is `candles`'s: an `extend` of it offers a trait, and this one offers none"
        ]
    );
}
