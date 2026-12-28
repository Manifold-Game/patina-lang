//! What the language server shows of a mod on the toy host, from the check alone:
//! spent values marked for an editor to grey out (entry 1047), and the quick fix
//! that writes a trait's missing function (P0425, entry 2459). Both are the core's,
//! so a host with no rules of its own has them.

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_db::Db;
use patina_lsp::tokens::{MODIFIERS, TYPES, tokens};
use patina_sema::Diagnostic;
use patina_toy::ToyHost;

const FILE: &str = "scripts/main.pta";

/// The check of a one-file mod of `text`, with its analysis kept.
fn checked(text: &str) -> (Vec<Diagnostic>, Arc<patina_db::Analysis>) {
    let mut db = Db::new(ToyHost.backend() as Arc<dyn HostBackend>);
    db.set_keep_analysis(true);
    db.set_file(FILE, text.to_string());
    let checked = db.check("editor", &ShapeLedger::default());
    let analysis = db.analysis().expect("the check keeps its analysis");
    (checked.diagnostics, analysis)
}

/// The modifiers of the `variable` token at the `nth` `word` of `text`, if there is one.
fn modifiers_at(text: &str, word: &str, nth: usize) -> Option<Vec<&'static str>> {
    let (_, a) = checked(text);
    let at = text
        .match_indices(word)
        .nth(nth)
        .expect("the word is there")
        .0 as u32;
    let t = tokens(text, Some((&a, FILE)))
        .into_iter()
        .find(|t| t.range.start == at && TYPES[t.ty as usize] == "variable")?;
    Some(
        MODIFIERS
            .iter()
            .enumerate()
            .filter(|(i, _)| t.modifiers & (1 << i) != 0)
            .map(|(_, m)| *m)
            .collect(),
    )
}

const VAULT: &str = "sole struct Key {
    code: int
}

actor Vault {
    fn melt(k: Key) -> int {
        let worth = k.code * 2
        k.destroy()
        return worth
    }

    fn go() -> int {
        let key = Key(code: 21)
        let seen = key.code
        let worth = melt(key)
        return worth + seen
    }
}
";

#[test]
fn a_unique_value_is_marked_spent_where_it_is_handed_over() {
    let (d, _) = checked(VAULT);
    assert!(!d.iter().any(Diagnostic::is_error), "{d:?}");
    // `melt(key)` hands the key over, and `k.destroy()` spends it.
    assert_eq!(modifiers_at(VAULT, "key)", 0), Some(vec!["spent"]));
    assert_eq!(modifiers_at(VAULT, "k.destroy", 0), Some(vec!["spent"]));
    // Reading a part spends nothing.
    assert_eq!(modifiers_at(VAULT, "key.code", 0), None);
    assert_eq!(modifiers_at(VAULT, "k.code", 0), None);
}

#[test]
fn a_value_used_after_it_is_handed_over_is_marked_spent_too() {
    let text = VAULT.replace("return worth + seen", "return worth + key.code");
    let (d, _) = checked(&text);
    assert!(d.iter().any(|d| d.code == "P0721"), "{d:?}");
    assert_eq!(modifiers_at(&text, "key.code", 1), Some(vec!["spent"]));
}

#[test]
fn the_legend_names_the_marks() {
    assert!(TYPES.contains(&"variable"));
    assert!(MODIFIERS.contains(&"spent") && MODIFIERS.contains(&"unchecked"));
}

/// `text` with the one fix of its one P0425 applied.
fn stubbed(text: &str) -> String {
    let (d, _) = checked(text);
    let missing: Vec<_> = d.iter().filter(|d| d.code == "P0425").collect();
    assert_eq!(missing.len(), 1, "{d:?}");
    let fix = &missing[0].fixes;
    assert_eq!(fix.len(), 1, "{:?}", missing[0]);
    assert_eq!(fix[0].title, "Add `name`");
    let edit = &fix[0].edits[0];
    let mut out = text.to_string();
    out.replace_range(
        edit.range.start as usize..edit.range.end as usize,
        &edit.insert,
    );
    out
}

#[test]
fn a_missing_trait_function_is_written_by_its_fix() {
    let text = "trait Named {
    fn name() -> string
}

actor Tag: Named {
    fn go() -> int {
        return 1
    }
}
";
    let fixed = stubbed(text);
    assert_eq!(
        fixed,
        "trait Named {
    fn name() -> string
}

actor Tag: Named {
    fn go() -> int {
        return 1
    }

    fn name() -> string {
    }
}
"
    );
    // The stub's one gap is said where it is: it gives nothing back yet.
    let (d, _) = checked(&fixed);
    assert!(!d.iter().any(|d| d.code == "P0425"), "{d:?}");
    let at = fixed.rfind("fn name").unwrap() as u32;
    assert!(
        d.iter().any(|d| d.is_error() && d.range.start >= at),
        "{d:?}"
    );
}

#[test]
fn a_stub_goes_inside_braces_on_one_line_and_into_a_struct() {
    let text = "value trait Named {
    fn name() -> string
}

struct Pin: Named {}
";
    assert_eq!(
        stubbed(text),
        "value trait Named {
    fn name() -> string
}

struct Pin: Named {
    fn name() -> string {
    }
}
"
    );
    let empty = "trait Named {
    fn name() -> string
}

actor Tag: Named {
}
";
    assert_eq!(
        stubbed(empty),
        "trait Named {
    fn name() -> string
}

actor Tag: Named {
    fn name() -> string {
    }
}
"
    );
}

/// The fix of a name written with the wrong first letter respells each use of it.
#[test]
fn a_respelled_name_is_respelled_everywhere() {
    for (text, then) in [
        (
            "actor A {\n    var Clicks = 0\n    on tick {\n        Clicks += 1\n        print(\"{Clicks}\")\n    }\n}\nactor B {\n    needs a: A\n    fn seen() -> int => a.Clicks\n}\n",
            "actor A {\n    var clicks = 0\n    on tick {\n        clicks += 1\n        print(\"{clicks}\")\n    }\n}\nactor B {\n    needs a: A\n    fn seen() -> int => a.clicks\n}\n",
        ),
        (
            "actor A {\n    on tick {\n        let Big = 3\n        print(\"{Big + Big}\")\n    }\n}\n",
            "actor A {\n    on tick {\n        let big = 3\n        print(\"{big + big}\")\n    }\n}\n",
        ),
        (
            "struct spot {\n    x: int\n}\nactor A {\n    var next: spot? = none\n    on start {\n        next = spot(x: 1)\n    }\n}\n",
            "struct Spot {\n    x: int\n}\nactor A {\n    var next: Spot? = none\n    on start {\n        next = Spot(x: 1)\n    }\n}\n",
        ),
    ] {
        let (said, analysis) = checked(text);
        let d = (said.iter())
            .find(|d| matches!(d.code, "P0401" | "P0405"))
            .unwrap_or_else(|| panic!("{said:?}"));
        let fix = patina_lsp::rename::everywhere(&analysis, &d.file, &d.fixes[0])
            .unwrap_or_else(|| panic!("no fix for all of {text}"));
        let mut edits = fix.edits.clone();
        edits.sort_by_key(|e| std::cmp::Reverse(e.range.start));
        let mut out = text.to_string();
        for e in edits {
            assert_eq!(e.file, None);
            out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
        }
        assert_eq!(out, then);
        assert_eq!(checked(&out).0, [], "{out}");
    }
}

#[test]
fn after_on_the_editor_offers_everything_a_handler_hears() {
    let text = "trait Weighs {\n    event tipped\n}\nactor Door {\n    pub event opened\n}\nactor Bell {\n    needs door: Door\n    event rang\n    on start {\n        emit rang\n    }\n}\n";
    let (_, analysis) = checked(text);
    let at = text.find("on start").unwrap() as u32;
    let offered = patina_lsp::complete::events(&analysis, "scripts/main.pta", at);
    let labels: Vec<&str> = offered.iter().map(|i| i.label.as_str()).collect();
    for want in [
        "start",
        "every",
        "tick",
        "rang",
        "door.opened",
        "Weighs.tipped",
    ] {
        assert!(labels.contains(&want), "{want}: {labels:?}");
    }
}
