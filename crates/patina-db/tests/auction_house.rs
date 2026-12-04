//! Rung 10's bytes: what the first and a further use of each new thing adds to a
//! shipped mod (a component without its names), and what the example's mod is, as
//! the ladder builds it. Printed as a table for the report
//! (`docs/slice-10-report.md`), and held to the orchestrator's gates ([`GATES`],
//! [`EXAMPLE_GATE`]; Q15). "Nothing unused costs a byte" is asserted in
//! `rung10_bytes.rs`, `freeze_backend.rs` and `grapple.rs`.

mod review_sema_support;

use review_sema_support::*;

const TYPES: &str = "pub amount Coins

struct Row {
    who: Player
    n: int
}

struct Other {
    a: int
    b: bool
}

enum Plain { a, b }
enum Carried { a(x: int), b }
";

/// A component with `members` of its own, whose `use` runs `body`.
fn probe(members: &str, body: &str) -> String {
    format!(
        "{TYPES}component Probe {{\n    var n = 0\n{members}    on use(by: Player) {{\n        n += 1\n{body}    }}\n}}\n"
    )
}

/// A built mod's bytes: shipped (without the two names sections), and in all.
fn bytes(files: &[(&str, &str)]) -> Option<(i64, i64)> {
    use wasmparser::{Parser, Payload};
    let o = build(files)?;
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    let all = linked.component.len();
    Some(((all - names) as i64, all as i64))
}

fn shipped(members: &str, body: &str) -> i64 {
    bytes(&[("scripts/p.pta", &probe(members, body))])
        .expect("an engine")
        .0
}

const ROWS: &str = "    var rows: [int: Row] = [:]\n";
const ROW_OPS: &str = "        rows[n] = Row(who: by, n: n)
        if let r = rows[1] { n += r.n }
        if let r = rows.remove(2) { n += r.n }
        for k, r in rows { n += k }
        for r in rows.values { n += r.n }
";
const OTHERS: &str = "    var others: [int: Other] = [:]\n";
const OTHER_OPS: &str = "        others[n] = Other(a: n, b: true)
        if let o = others[1] { n += o.a }
        if let o = others.remove(2) { n += o.a }
        for k, o in others { n += k }
        for o in others.values { n += o.a }
";
const FAILS: &str = "    pub fn plain(k: int) -> int fails Plain {
        if k < 0 { fail .a }
        return k
    }
";
const CARRIES: &str = "    pub fn carried(k: int) -> int fails Carried {
        if k < 0 { fail .a(k) }
        return k
    }
";
const CARRIES_TWO: &str = "    pub fn carried(k: int) -> int fails Carried {
        if k < 0 { fail .a(k) }
        if k > 100 { fail .b }
        return k
    }
";

/// The orchestrator's gates (`specs/rung-10.answers.md`, "Byte gates at the rung's
/// end"): each thing's first use and a further one, in bytes of a shipped mod, at
/// most (0: none is measured). Beside each, what it measured when the gates were
/// asserted (`0dcddca`, engine `14f4618ae2`).
const GATES: &[(&str, i64, i64)] = &[
    // 3,225 / 1,948
    (
        "a map of struct rows (set, get, remove, loop, values)",
        3_547,
        2_142,
    ),
    // 296
    ("a further `m[k] = v`", 325, 0),
    // 313
    ("`count(test)`", 323, 0),
    // 39: from perf-opt-1 the int compare's build no longer loads the row's
    // player, which it never reads (the optimiser drops unread loads); the player
    // compare's reads it. Both builds are smaller; the difference is the load
    // (12 before).
    ("player equality (against an int compare)", 43, 0),
    // 2,042 / 467. From N08 (2026-11-19) a mod whose requests carry a `string`
    // checks each for UTF-8 and refuses one that isn't in words: the probe's handler
    // takes one, 2,968 / 467 (2,233 before; the check 365, the warning's
    // `diagnostics.log` import and words 370). Re-gated at measured + 10%, approved by
    // the orchestrator as a trade (a correctness check worth its bytes).
    // defects-c (2026-11-19): 3,026 / 467, within the gate: the sender the engine
    // refuses to find fails the run in its words (D50), 58 bytes.
    // A2 (2026-11-30): a screen sends an `int` as a whole `F32` (a number written in its
    // document, or a script's number it shows), and the decoder takes it: 3,274 / 513
    // (3,026 before), 248 bytes. Re-gated at measured + 10%.
    ("a request handler", 3_601, 513),
    // 254. reach (O8, 2026-12-04): 239 before; the clock asks the world the code's
    // entity is in (`patina.host.here.space`), 288. Re-gated at measured + 10% under
    // the owner's delegation.
    ("`now()` and moment arithmetic (against an int)", 317, 0),
    // 11 / 51: from perf-opt-1 `carried`, small, is inlined where the probe calls
    // it, and stays for its other callers (it is `pub`): the second `fail` is in
    // both, twice its bytes (11 / 24 before).
    (
        "a function that fails with values (against a plain enum)",
        12,
        56,
    ),
    // 2,461
    ("`take(slot)` (against a map of stacks)", 2_708, 0),
    // 1,074
    ("`give(stack)` (the same)", 1_164, 0),
    // 1,335; 1,712 from defects-c (2026-11-19, on main `4257683`): a room the
    // engine refuses to read fails the run in its words (D50), and the gate is the
    // measurement and a tenth.
    ("`has_room_for(stack)` (the same)", 1_883, 0),
];

/// The example with its purse and mail, shipped, at most (the orchestrator's gate;
/// 45,342 measured when it was asserted, `0dcddca`).
const EXAMPLE_GATE: i64 = 48_183;

#[test]
fn what_each_new_thing_costs_in_bytes() {
    if build(&[("scripts/p.pta", &probe("", ""))]).is_none() {
        return;
    }
    let bare = shipped("", "");
    let mut rows: Vec<(&str, i64, i64)> = Vec::new();

    // A map of struct rows, every operation once; a second map of another row
    // type; a further `m[k] = v`.
    let one = shipped(ROWS, ROW_OPS);
    let two = shipped(&format!("{ROWS}{OTHERS}"), &format!("{ROW_OPS}{OTHER_OPS}"));
    rows.push((
        "a map of struct rows (set, get, remove, loop, values)",
        one - bare,
        two - one,
    ));
    let again = shipped(
        ROWS,
        &format!("{ROW_OPS}        rows[n + 1] = Row(who: by, n: 2)\n"),
    );
    rows.push(("a further `m[k] = v`", again - one, 0));

    // `count(test)`, over the map's values the probe reads already.
    let counted = shipped(
        ROWS,
        &format!("{ROW_OPS}        n += rows.values.count(r => r.n > 0)\n"),
    );
    rows.push(("`count(test)`", counted - one, 0));

    // Player equality, on a player kept in the map.
    let compared = shipped(
        ROWS,
        &format!("{ROW_OPS}        if let r = rows[3] {{ if r.who == by {{ n += 5 }} }}\n"),
    );
    let looked = shipped(
        ROWS,
        &format!("{ROW_OPS}        if let r = rows[3] {{ if r.n == 7 {{ n += 5 }} }}\n"),
    );
    rows.push((
        "player equality (against an int compare)",
        compared - looked,
        0,
    ));

    // Requests: a first, then a second.
    let req = "    on request add(player: Player, k: int, s: string) {\n        n += k\n    }\n";
    let req2 = "    on request take(player: Player, k: int, firm: bool) {\n        if firm { n -= k }\n    }\n";
    let first = shipped(req, "");
    let second = shipped(&format!("{req}{req2}"), "");
    rows.push(("a request handler", first - bare, second - first));

    // `now()` and moments, against an int var doing the same (the var's own
    // field in the part's codec is not the moment's).
    let timed = shipped(
        "    var at: Moment\n",
        "        at = now() + 1s\n        if now() > at { n += 1 }\n",
    );
    let counted_int = shipped(
        "    var at = 0\n",
        "        at = n + 1000\n        if n > at { n += 1 }\n",
    );
    rows.push((
        "`now()` and moment arithmetic (against an int)",
        timed - counted_int,
        0,
    ));

    // A function that fails with values, against one that fails with a plain enum;
    // and a second `fail`.
    let plain = shipped(FAILS, "        n += plain(n) ?? 0\n");
    let carried = shipped(CARRIES, "        n += carried(n) ?? 0\n");
    let carried_two = shipped(CARRIES_TWO, "        n += carried(n) ?? 0\n");
    rows.push((
        "a function that fails with values (against a plain enum)",
        carried - plain,
        carried_two - carried,
    ));

    // The item calls, each against the same mod without it: a map of stacks the
    // stack goes in and comes out of.
    let stacks = "    var held: [int: ItemStack] = [:]\n    fn keep(s: ItemStack) {\n        held[9] = s\n    }\n";
    let kept = "        if let s = held.remove(1) { keep(s) }\n";
    let without = shipped(stacks, kept);
    let took = shipped(
        stacks,
        &format!("{kept}        if let s = by.inventory.take(0) {{ keep(s) }}\n"),
    );
    rows.push(("`take(slot)` (against a map of stacks)", took - without, 0));
    let gave = shipped(
        stacks,
        &format!("{kept}        if let s = held.remove(2) {{ by.inventory.give(s) ?? keep(s) }}\n"),
    );
    rows.push(("`give(stack)` (the same)", gave - without, 0));
    let roomy = shipped(
        stacks,
        &format!(
            "{kept}        if let s = held[3] {{ if by.inventory.has_room_for(s) {{ n += 1 }} }}\n"
        ),
    );
    rows.push(("`has_room_for(stack)` (the same)", roomy - without, 0));

    eprintln!("== rung 10: what each new thing adds to a shipped mod, in bytes ==");
    eprintln!("| What | First use | A further one |");
    eprintln!("|---|---|---|");
    for (what, first, further) in &rows {
        eprintln!("| {what} | {first} | {further} |");
    }
    // Each held to its gate; every one over it named at once.
    let mut over = Vec::new();
    for (what, first, further) in &rows {
        let Some((_, gate, gate_further)) = GATES.iter().find(|(name, ..)| name == what) else {
            panic!("{what} has no gate");
        };
        if first > gate {
            over.push(format!("{what}: {first} over its gate of {gate}"));
        }
        if further > gate_further {
            over.push(format!(
                "{what}, a further one: {further} over its gate of {gate_further}"
            ));
        }
    }
    assert!(over.is_empty(), "over the gates: {over:#?}");
}

/// The example in one mod with the coin purse (rung 3's) and the mail (the compiler's
/// fixture), as the ladder built it before ladder-on-base put folder 05 on base-items.
#[test]
fn what_the_examples_mod_is() {
    let house = read("examples/scripts/05-auction-house/auction_house.pta");
    let purse = read("tests/mods/patina-coin/scripts/coin_purse.pta");
    let mail = read("crates/patina-db/tests/fixtures/mail.pta");
    let all = [
        ("scripts/auction_house.pta", house.as_str()),
        ("scripts/base__purse.pta", purse.as_str()),
        ("scripts/base__mail.pta", mail.as_str()),
    ];
    let Some((shipped, with_names)) = bytes(&all) else {
        return;
    };
    let (alone, _) = bytes(&all[1..]).expect("an engine");
    let (purse_alone, _) = bytes(&all[1..2]).expect("an engine");
    eprintln!(
        "== rung 10: the auction house with its stand-ins: {with_names} B, shipped {shipped} B =="
    );
    assert!(
        shipped <= EXAMPLE_GATE,
        "the example's mod, shipped: {shipped} over its gate of {EXAMPLE_GATE}"
    );
    eprintln!(
        "the purse alone {purse_alone} B shipped; the mail adds {} B; the house adds {} B",
        alone - purse_alone,
        shipped - alone
    );
}
