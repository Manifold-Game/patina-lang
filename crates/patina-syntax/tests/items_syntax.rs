//! items-1: what the tree parser reads for item behaviour [O6].
//!
//! - `item Lantern { … }` and `item Lantern: Carried { … }`: behaviour for an item
//!   kind, with a component's members.
//! - `item` stays a name: inside an item's code it is the stack a run is about.
//! - `merge .mean` after an item var's starting value, before or after `was`.

use patina_syntax::{Parse, ast, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

const LANTERN: &str = "item Lantern: Carried {
    let burn_rate = 1.0
    sync var fuel = 100.0 merge .mean
    sync(owner) var notes = 0 merge .max was scribbles
    var lightings = 0 was lit merge .keep

    on equipped(slot: Slot) {
        lightings += 1
        if item.count > 1 {
            fuel -= burn_rate
        }
    }
}
";

#[test]
fn an_item_reads_as_a_component_does() {
    let p = clean(LANTERN);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let items: Vec<_> = sf
        .kind_items()
        .filter(|k| k.word().is_some_and(|w| w.text == "item"))
        .collect();
    assert_eq!(items.len(), 1);
    let item = items[0];
    assert_eq!(item.name().unwrap().text, "Lantern");
    assert_eq!(
        item.traits()
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>(),
        ["Carried"]
    );
    let vars: Vec<_> = item
        .members()
        .filter_map(|m| match m {
            ast::Member::Var(v) => Some(v),
            _ => None,
        })
        .collect();
    let rules: Vec<_> = vars
        .iter()
        .map(|v| {
            let clause = v.clauses().next()?;
            assert_eq!(clause.word().unwrap().text, "merge");
            clause.case().map(|t| t.text.clone())
        })
        .collect();
    assert_eq!(
        rules,
        [Some("mean".into()), Some("max".into()), Some("keep".into())]
    );
    assert_eq!(vars[1].was().len(), 1);
    assert_eq!(vars[2].was().len(), 1);
    assert_eq!(
        p.tree
            .descendants()
            .iter()
            .filter_map(|n| ast::KindItem::cast(n))
            .count(),
        1
    );
}

#[test]
fn item_stays_a_name_and_merge_a_method() {
    let src = "component Bag {
    var item = 0
    on use(other) {
        item += 1
    }
}
";
    let p = clean(src);
    assert_eq!(
        p.tree
            .descendants()
            .iter()
            .filter_map(|n| ast::KindItem::cast(n))
            .filter(|k| k.word().is_some_and(|w| w.text == "item"))
            .count(),
        0
    );
    // `merge` after a dot is a call, not a clause.
    clean(
        "component Purse {
    var n = 0
    on use(other) {
        n = a.merge(b)
    }
}
",
    );
}
