//! Rung 11 (blocks): what the tree parser reads that it did not.
//!
//! - `block Nightbloom { … }` and `block Conveyor: Freezable { … }`: behaviour for a
//!   type of block [B1, X3], with a component's members.
//! - `block` stays a name: inside a block's code it is the block a run is about.
//! - `on every ~8min`, `on every 20t, chance: 0.05`, `on every 6min..10min` [B4].

use patina_syntax::{Mode, Parse, SyntaxKind as K, ast, parse, parse_file};

fn clean(src: &str) -> Parse {
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src);
    assert!(p.errors.is_empty(), "{src}\n{:?}", p.errors);
    // The old recogniser reads it too.
    if let Err(e) = parse(src, Mode::File) {
        panic!("the recogniser: {}:{}: {}\n{src}", e.line, e.col, e.message);
    }
    p
}

fn count(p: &Parse, kind: K) -> usize {
    p.tree
        .descendants()
        .iter()
        .filter(|n| n.kind == kind)
        .count()
}

fn handlers(p: &Parse) -> Vec<ast::Handler<'_>> {
    p.tree
        .descendants()
        .into_iter()
        .filter_map(ast::Handler::cast)
        .collect()
}

#[test]
fn the_examples_scripts_and_their_mistakes_parse() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scripts");
    for name in [
        "06-crops/nightbloom.pta",
        "06-crops/mistakes/b1.pta",
        "06-crops/mistakes/b2.pta",
        "06-crops/mistakes/b3.pta",
        "09-freeze-spell/beltworks__conveyor.pta",
        "09-freeze-spell/mistakes/r2.pta",
    ] {
        let src = std::fs::read_to_string(dir.join(name)).unwrap();
        let p = parse_file(&src);
        assert_eq!(p.tree.text(), src, "{name}");
        assert!(p.errors.is_empty(), "{name}: {:?}", p.errors);
        assert_eq!(count(&p, K::BlockItem), 1, "{name}");
        assert_eq!(count(&p, K::Component), 0, "{name}");
        if let Err(e) = parse(&src, Mode::File) {
            panic!(
                "the recogniser, {name}: {}:{}: {}",
                e.line, e.col, e.message
            );
        }
    }
}

#[test]
fn a_block_is_an_item_with_traits_and_a_components_members() {
    let p = clean(
        "block Conveyor: Freezable, Burnable {\n    let speed = 2\n    var watered = false\n\n    on use(player: Player) {\n        block.frozen = true\n    }\n\n    fn is_frozen() -> bool => block.frozen\n}\n",
    );
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let blocks: Vec<ast::BlockItem<'_>> = sf.blocks().collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(sf.components().count(), 0);
    let b = blocks[0];
    assert_eq!(b.name().unwrap().text, "Conveyor");
    assert_eq!(b.keyword().unwrap().text, "block");
    assert!(b.modifier().is_none());
    let traits: Vec<&str> = b.traits().iter().map(|t| t.text.as_str()).collect();
    assert_eq!(traits, ["Freezable", "Burnable"]);
    let members: Vec<&str> = b
        .members()
        .map(|m| match m {
            ast::Member::Setting(_) => "let",
            ast::Member::Var(_) => "var",
            ast::Member::Handler(_) => "on",
            ast::Member::Fn(_) => "fn",
            _ => "other",
        })
        .collect();
    // `var` is read, so the checker can say where a block's state belongs [B2].
    assert_eq!(members, ["let", "var", "on", "fn"]);
}

#[test]
fn block_is_a_name_inside_code() {
    let p = clean(
        "block Nightbloom {\n    on use(player: Player) {\n        if block.stage < 4 { return }\n        block.stage += 1\n        let spot = block.position + random_offset(within: 2)\n    }\n}\n",
    );
    assert_eq!(count(&p, K::BlockItem), 1);
    assert_eq!(count(&p, K::AssignStmt), 1);
    // A component may name a local `block` too: it is no keyword.
    let src = "component C {\n    on use(player: Player) {\n        let block = 3\n        player.tell(\"{block}\")\n    }\n}\n";
    let p = parse_file(src);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(count(&p, K::BlockItem), 0);
}

#[test]
fn a_modifier_before_block_is_kept_for_the_checker() {
    let p = parse_file("pub block B {\n}\n");
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let sf = ast::SourceFile::cast(&p.tree).unwrap();
    let b = sf.blocks().next().unwrap();
    assert_eq!(b.modifier().unwrap().text, "pub");
}

#[test]
fn every_takes_the_four_forms_of_b4() {
    let p = clean(
        "block B {\n    on every 2s { }\n    on every ~grow_time { }\n    on every 20t, chance: 0.05 { }\n    on every 6min..10min { }\n}\n",
    );
    let hs = handlers(&p);
    assert_eq!(hs.len(), 4);
    let interval = |h: ast::Handler<'_>| h.interval().unwrap().0.text().trim().to_string();
    assert_eq!(interval(hs[0]), "2s");
    assert!(hs[0].every_random().is_none() && hs[0].chance().is_none());
    assert_eq!(interval(hs[1]), "grow_time");
    assert_eq!(hs[1].every_random().unwrap().text, "~");
    assert_eq!(interval(hs[2]), "20t");
    assert_eq!(hs[2].chance().unwrap().0.text().trim(), "0.05");
    assert_eq!(
        &p.tree.text()[hs[2].chance_range().unwrap().start as usize
            ..hs[2].chance_range().unwrap().end as usize],
        ", chance: 0.05"
    );
    assert_eq!(interval(hs[3]), "6min..10min");
    assert!(hs[3].every_random().is_none());
}

#[test]
fn a_tilde_with_nothing_after_says_what_is_missing() {
    let src = "block B {\n    on every ~ { }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src, "every byte is kept");
    let e = p.errors.first().expect("an error");
    assert_eq!(
        e.message,
        "expected how often after `every`, such as `0.5s`"
    );
    // The block and its handler are still there.
    assert_eq!(count(&p, K::BlockItem), 1);
    assert_eq!(handlers(&p).len(), 1);
}

#[test]
fn a_chance_with_no_colon_is_an_error_and_the_rest_is_kept() {
    let src = "block B {\n    on every 20t, chance 0.05 { }\n    fn f() { }\n}\n";
    let p = parse_file(src);
    assert_eq!(p.tree.text(), src, "every byte is kept");
    assert!(!p.errors.is_empty());
    assert_eq!(count(&p, K::FnMember), 1, "{:?}", p.errors);
}
