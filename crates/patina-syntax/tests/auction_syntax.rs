//! Rung 10 (the auction house): what the tree parser reads that it did not.
//!
//! - `[int: Listing]`: a map type; `[:]` and `[1: a]`: maps written out [A5].
//! - `listings[id]`, `listings[id] = v`, `scores[team, or: 0]`: indexing [A5].
//! - `for id, listing in listings`: a map's key and value [A5].
//! - `on request sell(player: Player, …)`: a request [A7].
//! - `break`, `continue`, and `?? continue`, `?? break` [M8].
//! - `stack: look ItemStack` in a prelude's parameter [A6].

use patina_syntax::{Parse, SyntaxKind as K, ast, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    p
}

fn exprs(p: &Parse) -> Vec<ast::Expr<'_>> {
    p.tree
        .descendants()
        .into_iter()
        .filter_map(ast::Expr::cast)
        .collect()
}

fn kinds(p: &Parse) -> Vec<K> {
    p.tree.descendants().iter().map(|n| n.kind).collect()
}

#[test]
fn the_examples_script_and_its_mistakes_parse() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/scripts/05-auction-house");
    for name in [
        "auction_house.pta",
        "mistakes/a1.pta",
        "mistakes/a2.pta",
        "mistakes/a3.pta",
    ] {
        let src = std::fs::read_to_string(dir.join(name)).unwrap();
        let p = parse_file(&src);
        assert_eq!(p.tree.text(), src, "{name}");
        assert!(p.errors.is_empty(), "{name}: {:?}", p.errors);
    }
}

#[test]
fn a_map_type_has_a_key_and_a_value() {
    let p = clean(
        "component C {\n    sync var listings: [int: Listing] = [:]\n    var names: [string] = []\n}\n",
    );
    let types: Vec<ast::TypeRef<'_>> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::TypeRef::cast)
        .filter(|t| t.0.token_text("[").is_some())
        .collect();
    assert_eq!(types.len(), 2);
    let map = types[0];
    assert!(map.is_map());
    assert!(!map.is_list());
    assert_eq!(
        map.item().and_then(|t| t.name()).map(|t| t.text.as_str()),
        Some("int")
    );
    assert_eq!(
        map.map_value()
            .and_then(|t| t.name())
            .map(|t| t.text.as_str()),
        Some("Listing")
    );
    let list = types[1];
    assert!(list.is_list());
    assert!(!list.is_map());
    assert!(list.map_value().is_none());
}

#[test]
fn maps_written_out() {
    let p = clean(
        "component C {\n    on use() {\n        let a = [:]\n        let b = [1: \"x\", 2: \"y\"]\n        let c = [1, 2]\n    }\n}\n",
    );
    let maps: Vec<usize> = exprs(&p)
        .into_iter()
        .filter_map(|e| match e.kind() {
            ast::ExprKind::Map(entries) => {
                assert!(entries.iter().all(|(_, v)| v.is_some()));
                Some(entries.len())
            }
            _ => None,
        })
        .collect();
    assert_eq!(maps, [0, 2]);
    assert_eq!(kinds(&p).iter().filter(|k| **k == K::ListExpr).count(), 1);
    // A `:` inside a bracket of the first item's own does not make a map.
    let p = clean("component C {\n    on use() {\n        let d = [f(x: 1), 2]\n    }\n}\n");
    assert_eq!(kinds(&p).iter().filter(|k| **k == K::MapExpr).count(), 0);
}

#[test]
fn indexing_reads_and_assigns() {
    let p = clean(
        "component C {\n    on use() {\n        let l = listings[id] ?? fail .gone\n        listings[next_id] = l\n        scores[team, or: 0] += 1\n    }\n}\n",
    );
    let indexed: Vec<(String, Vec<Option<String>>)> = exprs(&p)
        .into_iter()
        .filter_map(|e| match e.kind() {
            ast::ExprKind::Index { base, args } => Some((
                base.map(|b| b.0.text().trim().to_string())
                    .unwrap_or_default(),
                args.iter()
                    .map(|a| a.label().map(|l| l.text.clone()))
                    .collect(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        indexed,
        [
            ("listings".to_string(), vec![None]),
            ("listings".to_string(), vec![None]),
            ("scores".to_string(), vec![None, Some("or".to_string())]),
        ]
    );
    assert_eq!(kinds(&p).iter().filter(|k| **k == K::AssignStmt).count(), 2);
    // A `[` after a space starts a list of its own.
    clean("component C {\n    on use() {\n        for n in [3, 2, 1] { }\n    }\n}\n");
}

#[test]
fn a_loop_over_a_map_names_its_key_and_value() {
    let p = clean(
        "component C {\n    on use() {\n        for id, listing in listings { }\n        for n in numbers { }\n    }\n}\n",
    );
    let loops: Vec<(String, Option<String>)> = p
        .tree
        .descendants()
        .into_iter()
        .filter(|n| n.kind == K::ForStmt)
        .map(|n| {
            let f = ast::ForStmt(n);
            (
                f.name().map(|t| t.text.clone()).unwrap_or_default(),
                f.value_name().map(|t| t.text.clone()),
            )
        })
        .collect();
    assert_eq!(
        loops,
        [
            ("id".to_string(), Some("listing".to_string())),
            ("n".to_string(), None),
        ]
    );
}

#[test]
fn a_request_handler_names_its_request() {
    let p = clean(
        "component House {\n    on request sell(player: Player, slot: int, price: int) {\n        return\n    }\n    on use(player: Player) { }\n}\n",
    );
    let handlers: Vec<(Option<String>, Vec<String>, usize)> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Handler::cast)
        .map(|h| {
            (
                h.family().and_then(|f| f.name()).map(|t| t.text.clone()),
                h.event().iter().map(|t| t.text.clone()).collect(),
                h.params().count(),
            )
        })
        .collect();
    assert_eq!(
        handlers,
        [
            (Some("sell".to_string()), vec![], 3),
            (None, vec!["use".to_string()], 1),
        ]
    );
}

#[test]
fn break_continue_and_the_ways_out_of_or_else() {
    let p = clean(
        "component C {\n    on use() {\n        for n in xs {\n            if n > 3 { break }\n            let v = find(n) ?? continue\n            let w = find(n) ?? break\n            continue\n        }\n        match x {\n            .a => continue\n            else => break\n        }\n    }\n}\n",
    );
    let k = kinds(&p);
    assert_eq!(k.iter().filter(|k| **k == K::BreakStmt).count(), 3);
    assert_eq!(k.iter().filter(|k| **k == K::ContinueStmt).count(), 3);
    let exits: Vec<&str> = exprs(&p)
        .into_iter()
        .filter_map(|e| match e.kind() {
            ast::ExprKind::OrExit { exit, .. } => Some(match exit {
                ast::ArmBody::Continue(_) => "continue",
                ast::ArmBody::Break(_) => "break",
                _ => "other",
            }),
            _ => None,
        })
        .collect();
    assert_eq!(exits, ["continue", "break"]);
}

#[test]
fn break_and_continue_are_keywords() {
    let p = parse_file("component C {\n    on use() {\n        let continue = 1\n    }\n}\n");
    assert_eq!(
        p.errors.first().map(|e| e.message.as_str()),
        Some("`continue` is a keyword, so it can't be a name: nothing could refer to it")
    );
}

#[test]
fn a_prelude_parameter_may_look() {
    let p = clean(
        "host fn Inventory.has_room_for(stack: look ItemStack) -> bool = \"Inventory.room_for\"\nhost fn Inventory.give(stack: ItemStack) = \"Amount.place\"\n",
    );
    let looks: Vec<bool> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Param::cast)
        .map(|prm| prm.look().is_some())
        .collect();
    assert_eq!(looks, [true, false]);
    // The type is still read after `look`.
    let names: Vec<String> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::Param::cast)
        .filter_map(|prm| prm.ty().and_then(|t| t.name()).map(|t| t.text.clone()))
        .collect();
    assert_eq!(names, ["ItemStack", "ItemStack"]);
}

#[test]
fn a_prelude_function_may_fail() {
    let p = clean(
        "host fn Inventory.give(stack: ItemStack) fails BagFull = \"Amount.place\"\nhost fn Inventory.take(slot: int) -> ItemStack? = \"Amount.lift\"\n",
    );
    let items: Vec<(Option<String>, Option<String>)> = p
        .tree
        .descendants()
        .into_iter()
        .filter_map(ast::HostItem::cast)
        .map(|h| {
            (
                h.ty().and_then(|t| t.name()).map(|t| t.text.clone()),
                h.fails().and_then(|t| t.name()).map(|t| t.text.clone()),
            )
        })
        .collect();
    assert_eq!(
        items,
        [
            (None, Some("BagFull".to_string())),
            (Some("ItemStack".to_string()), None),
        ]
    );
}
