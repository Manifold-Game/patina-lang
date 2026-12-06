//! Decided rules of "Networking and UI" (docs/decisions.md) about a part's persist
//! version, published through the driver's session as `patina publish` records it.
//!
//! - a var that was a `string` and becomes a `text` is declared as the engine's
//!   `List(U8)`, and its part's persist version rises.

mod review_driver_support;

use std::collections::BTreeMap;

use patina_sema::Assets;
use review_driver_support::{Session, backend};

/// The newest row of `part`: its version and the rest of its line.
fn newest(s: &Session, part: &str) -> (u16, String) {
    s.ledger
        .text()
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.splitn(3, ' ');
            (it.next()? == part).then_some(())?;
            Some((
                it.next()?.parse().ok()?,
                it.next().unwrap_or("").to_string(),
            ))
        })
        .max_by_key(|(v, _)| *v)
        .unwrap_or_else(|| panic!("no row for {part} in:\n{}", s.ledger.text()))
}

const SIGN: &str = "component Counter {
    sync var clicks = 0
    sync var words = \"hello\"

    on use(by: Player) {
        clicks += 1
    }
}
";

/// A text var's kind is the engine's `List(U8)`: a var that was a string and is now
/// a text changes what the engine is told of the part, so the part's persist version
/// rises, and an old save isn't read by guessing its form.
#[test]
fn a_string_var_made_text_raises_its_parts_version() {
    let Some(backend) = backend() else { return };
    let mut s = Session::new(&backend, "patina-counter", Assets::default());
    let files = |text: &str| -> BTreeMap<String, String> {
        [("scripts/counter.pta".to_string(), text.to_string())].into()
    };
    let b = s.publish(&files(SIGN));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    let (v, row) = newest(&s, "counter--public");
    assert_eq!(v, 1);
    assert!(row.contains("words:string"), "{row}");
    let b = s.publish(&files(
        &SIGN.replace("sync var words = ", "sync var words: text = "),
    ));
    assert!(b.linked.is_some(), "{:#?}", s.rendered(&b));
    let (v, row) = newest(&s, "counter--public");
    assert_eq!(v, 2, "{}", s.ledger.text());
    assert!(
        row.contains("words:text") && row.contains("List(U8)"),
        "{row}"
    );
}
