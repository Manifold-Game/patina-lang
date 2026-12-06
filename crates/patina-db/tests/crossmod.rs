//! crossmod-1: mods working together [X1-X5]. A provider mod and a dependent built
//! against its `pub` surface, as `patina build --with` builds them: what the surface
//! says, what the checker accepts and refuses across the two, and what each side
//! declares to the host. Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use patina_manifold::ManifoldLinked;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use review_backend_support::*;

/// A provider: a trait with an event, a component offering it, and functions of
/// each kind a dependent may call.
const BELTS: &str = "pub trait Freezable {
    fn freeze(length: time) acts
    event thawed()
}

trait Quiet {
    fn hush() acts
}

pub component Conveyor: Freezable, Quiet {
    var frozen_for = 0s
    pub var speed = 2

    fn freeze(length: time) acts {
        frozen_for = length
    }

    fn hush() acts {
        speed = 0
    }

    pub fn slow_down() {
        wait 1s
        speed = 1
    }

    pub fn nudge(n: int) {
        speed += n
    }
}
";

/// Build the provider `belts` and give its surface.
fn belts(backend: &Arc<Backend>, text: &str) -> patina_sema::Interface {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/belts.pta", text.to_string());
    let b = db.build("belts", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the provider builds: {errors:#?}");
    db.interface("belts")
}

/// Build the dependent `game` from `text`, against `surfaces`.
fn dependent(backend: &Arc<Backend>, text: &str, surfaces: Vec<patina_sema::Interface>) -> Build {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.build("game", &Default::default())
}

fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn d0_the_surface_marks_what_waits_and_says_what_a_component_offers() {
    let Some(backend) = backend() else { return };
    let s = belts(&backend, BELTS);
    // A function that waits is marked, so a dependent knows (it was not, and the
    // call failed only at run time).
    assert!(s.text.contains("pub fn slow_down() // waits"), "{}", s.text);
    assert!(s.text.contains("pub fn nudge(n: int)\n"), "{}", s.text);
    // The `pub` traits a component offers are on it; a private one isn't.
    assert!(
        s.text.contains("pub component Conveyor: Freezable {"),
        "{}",
        s.text
    );
}

/// A provider whose `pub fn` waits and gives a value back [crossmod-1 W].
const KILN: &str = "pub component Kiln {
    var heat = 0

    pub fn fire(to: int) -> int {
        wait 1s
        heat = to
        return heat
    }
}
";

#[test]
fn w_a_dependencys_function_that_waits_is_offered_and_waited_on() {
    let Some(backend) = backend() else { return };
    // The provider offers it: the host runs its entry, which answers from a task.
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/kiln.pta", KILN.to_string());
    let b = db.build("kiln", &Default::default());
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let linked = b.linked.expect("it links");
    let decls = declared(&backend, &linked);
    let functions = items(at(&decls, "calls.functions"));
    assert!(
        functions
            .iter()
            .any(|f| text(at(f, "name")) == "kiln::Kiln.fire"),
        "{functions:?}"
    );
    let surface = db.interface("kiln");
    assert!(
        surface
            .text
            .contains("pub fn fire(to: int) -> int // waits"),
        "{}",
        surface.text
    );
    // The dependent's call waits with it, where its code may wait.
    let d = dependent(
        &backend,
        "component Potter {
    needs oven: Kiln
    var got = 0

    on use(by: Player) {
        got = oven.fire(5)
    }
}
",
        vec![surface.clone()],
    );
    assert!(errors(&d).is_empty(), "{:#?}", errors(&d));
    let linked = d.linked.expect("it links");
    let uses = items(at(&declared(&backend, &linked), "calls.uses")).to_vec();
    assert!(
        uses.iter()
            .any(|u| text(at(u, "name")) == "kiln::Kiln.fire"),
        "{uses:?}"
    );
    // Started, it is a task of the caller's, kept and cancelled; raced, an arm of
    // `wait first` [lists-seams S4, S5]: through a function the caller's component
    // gets, which makes the call and waits with it.
    let d = dependent(
        &backend,
        "component Potter {
    needs oven: Kiln
    var firing: Task? = none
    var got = 0

    on use(by: Player) {
        firing = start oven.fire(5)
    }

    fn race() {
        wait first {
            oven.fire(6) => { got = 1 }
            3s => { got = 2 }
        }
    }
}
",
        vec![surface],
    );
    assert!(errors(&d).is_empty(), "{:#?}", errors(&d));
    let linked = d.linked.expect("it links");
    let uses = items(at(&declared(&backend, &linked), "calls.uses")).to_vec();
    assert!(
        uses.iter()
            .any(|u| text(at(u, "name")) == "kiln::Kiln.fire"),
        "{uses:?}"
    );
}

#[test]
fn d0_a_dependencys_trait_event_is_heard_through_needs() {
    // `on belt.thawed`: the event of the trait the dependency's component offers, as
    // its own `pub event` is (P0501 before: the surface dropped `: Freezable`).
    let Some(backend) = backend() else { return };
    let s = belts(&backend, BELTS);
    let b = dependent(
        &backend,
        "component Watcher {
    needs belt: Conveyor
    var thaws = 0

    on belt.thawed {
        thaws += 1
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

#[test]
fn d0_extend_names_no_traits_for_a_type_that_cannot_offer_them_here() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "trait Hot {
    fn heat() -> int
}

struct Coal {
    n: int
}

extend Coal: Hot {
    fn heat() -> int => 3
}
",
        Vec::new(),
    );
    let e = errors(&b);
    assert!(e.iter().any(|(c, _)| *c == "P0447"), "{e:#?}");
}

#[test]
fn d_a_mod_not_under_deps_gives_no_event_to_hear() {
    // dec:56-59: a handler of another mod's `pub event` is an error when that mod
    // isn't a dependency. Its names come only from `[deps]`' surfaces, so the
    // component, and the event through it, aren't there to name.
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "component Watcher {
    needs belt: Conveyor
    var thaws = 0

    on belt.thawed {
        thaws += 1
    }
}
",
        Vec::new(),
    );
    let e = errors(&b);
    assert!(!e.is_empty(), "it doesn't build");
    assert!(
        e.iter().any(|(_, m)| m.contains("Conveyor")),
        "the component is unknown: {e:#?}"
    );
}

/// A provider whose functions take and give lists and maps, and fail.
const LEDGER: &str = "pub enum Short { empty, few(left: int) }

pub struct Line {
    name: string
    count: int
}

pub component Ledger {
    var stock = 3

    pub fn totals(lines: [Line]) -> [string: int] {
        var out: [string: int] = [:]
        for line in lines {
            out[line.name] = line.count
        }
        return out
    }

    pub fn names(of: [string: int]) -> [string] {
        return of.keys
    }

    pub fn take(n: int) -> int fails Short {
        if stock == 0 {
            fail .empty
        }
        if n > stock {
            fail .few(stock)
        }
        stock -= n
        return n
    }
}
";

#[test]
fn v_lists_and_maps_cross_a_call_both_ways() {
    let Some(backend) = backend() else { return };
    let s = belts(&backend, LEDGER);
    let b = dependent(
        &backend,
        "component Clerk {
    needs ledger: Ledger
    var counted = 0

    on use(by: Player) {
        let totals = ledger.totals([Line(name: \"a\", count: 2), Line(name: \"b\", count: 5)])
        let names = ledger.names(totals)
        counted = names.count
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

/// A crier: tells a player the caller's message, and gives one of its own back.
const CRIER: &str = "pub component Crier {
    var cried = 0

    pub fn cry(to: Player, message: text) {
        to.tell(message)
        cried += 1
    }

    pub fn greeting() -> text {
        return \"Welcome to the belts.\"
    }
}
";

/// A `text` crosses a call as an argument and as the result: its message's bytes, a
/// template's values with it, and the callee tells the caller's message [C11; rung
/// 18, V].
#[test]
fn w_a_text_crosses_a_call_both_ways() {
    let Some(backend) = backend() else { return };
    let s = belts(&backend, CRIER);
    let b = dependent(
        &backend,
        "component Herald {
    needs crier: Crier
    var heard = 0

    on use(by: Player) {
        crier.cry(by, message: \"Hear ye!\")
        heard += 1
        crier.cry(by, message: \"{heard} heard so far.\")
        by.tell(crier.greeting())
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

/// A `text` crosses in a list too, and the callee tells each: the caller's messages
/// (X4 batch; before, P0215 refused it). `x4_compound.rs` has the bytes.
#[test]
fn w_a_list_of_texts_crosses() {
    let Some(backend) = backend() else { return };
    let s = belts(
        &backend,
        "pub component Crier {
    var n = 0

    pub fn cry_all(to: Player, messages: [text]) {
        for m in messages { to.tell(m) }
    }
}
",
    );
    let b = dependent(
        &backend,
        "component Herald {
    needs crier: Crier

    on use(by: Player) {
        crier.cry_all(by, messages: [\"a\", \"b\"])
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

#[test]
fn s1_lists_of_entities_and_players_cross_a_call() {
    let Some(backend) = backend() else { return };
    let s = belts(
        &backend,
        "pub struct Seat {
    who: Entity
    row: int
}

pub component Roster {
    var n = 0

    pub fn count(of: [Entity]) -> int {
        return of.count
    }

    pub fn echo(of: [Entity]) -> [Entity] {
        return of
    }

    pub fn seated(of: [Seat]) -> [Entity: int] {
        var out: [Entity: int] = [:]
        for s in of {
            out[s.who] = s.row
        }
        return out
    }

    pub fn here(of: [Player]) -> [Player] {
        return of
    }

    pub fn scores(of: [Player: int]) -> int {
        var sum = 0
        for p, k in of {
            sum += k
        }
        return sum
    }
}
",
    );
    let b = dependent(
        &backend,
        "component Caller {
    needs roster: Roster
    var seen = 0

    on use(by: Player) {
        seen = roster.count([entity])
        let back = roster.echo([entity, entity])
        let rows = roster.seated([Seat(who: entity, row: 2)])
        let players = roster.here(entity.players)
        var points: [Player: int] = [:]
        points[by] = 3
        seen += back.count + rows.count + players.count + roster.scores(points)
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

/// lists-seams S2: a thing, a list of things and an optional thing cross a call to a
/// `pub fn` and come back, from a mod whose things are narrow and from one whose
/// things are wide (it keeps them past the tick).
#[test]
fn s2_things_cross_a_call() {
    let Some(backend) = backend() else { return };
    let s = belts(
        &backend,
        "pub trait Counted {
    fn tick()
}

pub component Roster {
    var n = 0

    pub fn count(of: [Counted]) -> int {
        for t in of {
            t.tick()
        }
        return of.count
    }

    pub fn one(t: Counted) -> [Counted] {
        t.tick()
        return [t, t]
    }

    pub fn maybe(t: Counted?) -> Counted? {
        return t
    }
}
",
    );
    for caller in [
        "component Caller {
    needs roster: Roster

    on use(by: Player) {
        let found = world.all(Counted)
        let n = roster.count(found)
        if let t = found.first {
            let two = roster.one(t)
            let back = roster.maybe(t)
        }
    }
}
",
        "component Caller {
    needs roster: Roster
    var kept: [Counted] = []

    on use(by: Player) {
        kept = world.all(Counted)
        let n = roster.count(kept)
        if let t = kept.first {
            kept = roster.one(t)
        }
    }
}
",
    ] {
        let b = dependent(&backend, caller, vec![s.clone()]);
        assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
        assert!(b.linked.is_some(), "it links");
    }
}

/// lists-seams S3: a struct's trait value, alone and in a list, crosses a call to a
/// `pub fn` by its struct's name and bytes; the dependency's function is called as
/// itself (no copy is asked of it), and a trait value comes back.
#[test]
fn s3_trait_values_cross_a_call() {
    let Some(backend) = backend() else { return };
    let s = belts(
        &backend,
        "pub trait Goal {
    fn goal() -> int
}

pub struct Collect: Goal {
    n: int

    fn goal() -> int {
        return n * 10
    }
}

pub component Book {
    var seen = 0

    pub fn goal_of(t: Goal) -> int {
        seen += 1
        return t.goal()
    }

    pub fn total(of: [Goal]) -> int {
        var sum = 0
        for t in of {
            sum += t.goal()
        }
        return sum
    }

    pub fn first(of: [Goal]) -> [Goal] {
        return of
    }

    pub fn pair(a: Goal, b: Goal) -> [Goal] {
        return [a, b]
    }
}
",
    );
    let b = dependent(
        &backend,
        "component Caller {
    needs book: Book
    var one = 0
    var sum = 0

    on use(by: Player) {
        one = book.goal_of(Collect(n: 3))
        let all = book.pair(Collect(n: 1), b: Collect(n: 2))
        sum = book.total(all) + book.first(all).count
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let linked = b.linked.as_ref().expect("it links");
    assert!(
        linked
            .pir
            .functions
            .iter()
            .all(|f| !f.name.contains("goal_of#")),
        "no copy of the dependency's function is asked for"
    );
}

/// lists-seams S6: a loop whose body only calls a trait's function on each thing,
/// with steady arguments, is one call of the each entry (`calls.call-each` for
/// other mods' things); a loop whose argument is a var, or that does more, or in a
/// mod whose things are wide, stays one call a thing.
#[test]
fn s6_a_loop_of_trait_calls_is_one_call_each() {
    let Some(backend) = backend() else { return };
    let s = belts(
        &backend,
        "pub trait Counted {
    fn tick(by: int) acts
}

pub component Roster: Counted {
    var n = 0

    fn tick(by: int) acts {
        n += by
    }
}
",
    );
    let each = "patina.each.Counted.tick";
    let cases = [
        (
            "component Caller: Counted {
    var total = 0

    fn tick(by: int) acts {
        total += by
    }

    on use(by: Player) {
        let k = 3
        for t in world.all(Counted) {
            t.tick(k)
        }
    }
}
",
            true,
        ),
        (
            "component Caller {
    var total = 1

    on use(by: Player) {
        for t in world.all(Counted) {
            t.tick(total)
        }
    }
}
",
            false,
        ),
        (
            "component Caller {
    var total = 1

    on use(by: Player) {
        for t in world.all(Counted) {
            t.tick(2)
            total += 1
        }
    }
}
",
            false,
        ),
        (
            "component Caller {
    var kept: [Counted] = []

    on use(by: Player) {
        kept = world.all(Counted)
        for t in kept {
            t.tick(2)
        }
    }
}
",
            false,
        ),
    ];
    for (text, one_call) in cases {
        let b = dependent(&backend, text, vec![s.clone()]);
        assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
        let linked = b.linked.as_ref().expect("it links");
        let has = linked.pir.function(each).is_some();
        assert_eq!(has, one_call, "{text}");
        if one_call {
            let f = patina_ir::print::function(linked.pir.function(each).unwrap());
            assert!(f.contains("call-each"), "{f}");
            assert!(
                f.contains("patina.trait.Counted.tick"),
                "own things directly: {f}"
            );
        }
    }
}

#[test]
fn f_a_dependencys_function_that_fails_is_handled_as_a_mods_own() {
    let Some(backend) = backend() else { return };
    let s = belts(&backend, LEDGER);
    // The failure crosses as its error's value: `??`, `match` and `try` read it.
    assert!(
        s.text.contains("pub fn take(n: int) -> int fails Short"),
        "{}",
        s.text
    );
    let b = dependent(
        &backend,
        "component Clerk {
    needs ledger: Ledger
    var got = 0
    var short = 0

    on use(by: Player) {
        got = ledger.take(2) ?? 0
        match ledger.take(5) {
            n: int => { got += n }
            .few(left) => { short = left }
            else => { short = -1 }
        }
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

#[test]
fn f_an_unhandled_failure_of_a_dependencys_function_is_p0703() {
    let Some(backend) = backend() else { return };
    let s = belts(&backend, LEDGER);
    let b = dependent(
        &backend,
        "component Clerk {
    needs ledger: Ledger
    var got = 0

    on use(by: Player) {
        got = ledger.take(2)
    }
}
",
        vec![s],
    );
    let e = errors(&b);
    assert!(e.iter().any(|(c, _)| *c == "P0703"), "{e:#?}");
}

/// Build `text` as the contract mod `vocab` (`kind = "contract"`).
fn contract(backend: &Arc<Backend>, text: &str) -> (Build, patina_sema::Interface) {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_contract(true);
    db.set_file("scripts/vocab.pta", text.to_string());
    let b = db.build("vocab", &Default::default());
    let surface = db.interface("vocab");
    (b, surface)
}

#[test]
fn k_a_contract_mod_holds_traits_enums_and_structs_only() {
    let Some(backend) = backend() else { return };
    let (b, _) = contract(
        &backend,
        "pub trait Burnable {
    fn ignite(heat: int) acts
    fn is_lit() -> bool => false
}

pub enum Fuel { wood, coal }

pub struct Flame {
    heat: int
    fn hotter() -> int => heat + 1
}

pub component Furnace {
    var lit = false
}
",
    );
    let e = errors(&b);
    let words: Vec<&str> = e.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(e.iter().filter(|(c, _)| *c == "P0448").count(), 2, "{e:#?}");
    assert!(
        words.iter().any(|m| m.contains("a struct's function")),
        "{words:?}"
    );
    assert!(
        words.iter().any(|m| m.contains("not a component")),
        "{words:?}"
    );
}

#[test]
fn k_a_contract_mods_trait_is_offered_and_its_default_compiled_in() {
    let Some(backend) = backend() else { return };
    let (b, surface) = contract(
        &backend,
        "pub trait Burnable {
    fn ignite(heat: int) acts
    fn is_lit() -> bool => false
}

pub enum Fuel { wood, coal }
",
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let d = dependent(
        &backend,
        "component Log: Burnable {
    var heat = 0

    fn ignite(amount: int) acts {
        heat = amount
    }
}
",
        vec![surface],
    );
    assert!(errors(&d).is_empty(), "{:#?}", errors(&d));
    assert!(d.linked.is_some(), "it links");
}

/// A provider that marks some of its surface `deprecated("…")`.
const OLD_LEDGER: &str = "deprecated(\"use `Lack`\") pub enum Short { empty, few(left: int) }

pub enum Lack { none }

deprecated(\"use `Stock`\") pub component Ledger {
    var stock = 3

    deprecated(\"use `count`\") pub fn tally() -> int {
        return stock
    }

    pub fn count() -> int {
        return tally()
    }

    deprecated() pub event emptied()
}
";

#[test]
fn i_what_a_dependency_deprecates_is_on_its_surface_and_warned_where_used() {
    let Some(backend) = backend() else { return };
    let s = belts(&backend, OLD_LEDGER);
    // The marks are on the surface, and a deprecated `pub` item is still `pub`.
    for line in [
        "deprecated(\"use `Lack`\") pub enum Short",
        "deprecated(\"use `Stock`\") pub component Ledger {",
        "    deprecated(\"use `count`\") pub fn tally() -> int",
        "    pub fn count() -> int",
        "deprecated() pub event emptied()",
    ] {
        assert!(s.text.contains(line), "{line:?} in:\n{}", s.text);
    }
    let b = dependent(
        &backend,
        "component Clerk {
    needs ledger: Ledger
    var got = 0

    on use(by: Player) {
        let why = Short.empty
        got = ledger.tally() + ledger.count()
    }

    on ledger.emptied {
        got = 0
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(
        b.linked.is_some(),
        "it links: a deprecated item still works"
    );
    let warned: Vec<(&str, String, Option<String>)> = b
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0449")
        .map(|d| (d.code, d.message.clone(), d.help.clone()))
        .collect();
    let named = |what: &str| {
        warned
            .iter()
            .filter(|(_, m, _)| m.starts_with(&format!("`{what}`")))
            .count()
    };
    assert_eq!(named("Ledger"), 1, "{warned:#?}");
    assert_eq!(named("Short"), 1, "{warned:#?}");
    assert_eq!(named("tally"), 1, "{warned:#?}");
    assert_eq!(named("emptied"), 1, "{warned:#?}");
    assert_eq!(named("count"), 0, "{warned:#?}");
    assert!(
        warned
            .iter()
            .any(|(_, m, h)| m.contains("`belts`") && h.as_deref() == Some("use `count`")),
        "{warned:#?}"
    );
}

#[test]
fn i_a_mods_own_use_of_what_it_deprecates_is_no_warning() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/belts.pta", OLD_LEDGER.to_string());
    let b = db.build("belts", &Default::default());
    assert!(
        !b.diagnostics.iter().any(|d| d.code == "P0449"),
        "{:#?}",
        b.diagnostics
    );
}

/// A mod whose component offers no trait: what a glue mod offers one for.
const PUMPS: &str = "pub component Pump {
    pub var rate = 1

    pub fn set_rate(r: int) {
        rate = r
    }
}
";

/// Build the provider `id` from `text` and give its surface.
fn provider(backend: &Arc<Backend>, id: &str, text: &str) -> patina_sema::Interface {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file(&format!("scripts/{id}.pta"), text.to_string());
    let b = db.build(id, &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{id} builds: {errors:#?}");
    db.interface(id)
}

#[test]
fn g_a_glue_mod_offers_a_dependencys_trait_for_another_dependencys_component() {
    let Some(backend) = backend() else { return };
    let surfaces = || vec![belts(&backend, BELTS), provider(&backend, "pumps", PUMPS)];
    for written in ["Pump", "pumps.Pump"] {
        let b = dependent(
            &backend,
            &format!(
                "extend {written}: Freezable {{
    fn freeze(length: time) acts {{
        if self.rate > 0 {{
            self.set_rate(0)
        }}
    }}
}}
"
            ),
            surfaces(),
        );
        assert!(errors(&b).is_empty(), "{written}: {:#?}", errors(&b));
        let linked = b.linked.expect("it links");
        // The offer is the dependency's component's: a call of `freeze` on a pump
        // runs the glue's function.
        let decls = declared(&backend, &linked);
        let offers = items(at(&decls, "calls.offers"));
        let pump = patina_manifold::xcalls::component_type("pumps", "Pump");
        assert!(
            offers.iter().any(|o| uint(at(o, "component")) == pump),
            "{written}: {offers:?}"
        );
        let functions = items(at(&decls, "calls.functions"));
        let freeze = functions
            .iter()
            .find(|f| text(at(f, "name")) == "game::Pump.freeze")
            .unwrap_or_else(|| panic!("{written}: {functions:?}"));
        // It holds nothing of its own on the pump.
        assert!(items(at(freeze, "access.writes")).is_empty(), "{freeze:?}");
    }
}

#[test]
fn g_a_glue_mod_names_a_dependencys_pub_component_and_writes_the_trait() {
    let Some(backend) = backend() else { return };
    let surfaces = || vec![belts(&backend, BELTS), provider(&backend, "pumps", PUMPS)];
    let codes = |text: &str| -> Vec<&'static str> {
        errors(&dependent(&backend, text, surfaces()))
            .into_iter()
            .map(|(c, _)| c)
            .collect()
    };
    // No such component.
    assert!(
        codes("extend Valve: Freezable {\n    fn freeze(length: time) acts {\n    }\n}\n")
            .contains(&"P0424")
    );
    // Qualified by a mod that doesn't give it.
    assert!(
        codes("extend belts.Pump: Freezable {\n    fn freeze(length: time) acts {\n    }\n}\n")
            .contains(&"P0424")
    );
    // No such trait.
    assert!(codes("extend Pump: Meltable {\n}\n").contains(&"P0421"));
    // The trait's function not written.
    assert!(codes("extend Pump: Freezable {\n}\n").contains(&"P0425"));
    // Its `self` is the pump's surface only: no var of it can be written.
    assert!(!codes(
        "extend Pump: Freezable {\n    fn freeze(length: time) acts {\n        self.rate = 0\n    }\n}\n"
    )
    .is_empty());
}

/// A provider whose component offers a trait's function that can fail.
const MILLS: &str = "pub enum Jam { stuck(at: int) }

pub trait Machine {
    fn run(speed: int) -> int fails Jam acts
}

pub component Mill: Machine {
    var turns = 0

    fn run(speed: int) -> int fails Jam acts {
        if turns + speed > 10 {
            fail .stuck(turns)
        }
        turns += speed
        return turns
    }
}
";

#[test]
fn t_a_trait_function_that_fails_is_offered_and_its_failure_handled_through_the_thing() {
    let Some(backend) = backend() else { return };
    let mills = provider(&backend, "mills", MILLS);
    let b = dependent(
        &backend,
        "component Miller {
    var got = 0
    var stuck = 0

    on use(by: Player) {
        for m in world.all(Machine) {
            got += m.run(2) ?? 0
            match m.run(20) {
                n: int => { got += n }
                .stuck(at) => { stuck = at }
                else => {}
            }
        }
    }
}
",
        vec![mills.clone()],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
    // Unhandled, it is the mod's own failing call's error.
    let b = dependent(
        &backend,
        "component Miller {
    var got = 0

    on use(by: Player) {
        for m in world.all(Machine) {
            got = m.run(2)
        }
    }
}
",
        vec![mills],
    );
    assert!(
        errors(&b).iter().any(|(c, _)| *c == "P0703"),
        "{:#?}",
        errors(&b)
    );
}

/// Build the dependent `game` from `text` against `surfaces`, its dependencies in
/// `optional` marked `optional = true`.
fn with_optional(
    backend: &Arc<Backend>,
    text: &str,
    surfaces: Vec<patina_sema::Interface>,
    optional: &[&str],
) -> Build {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.set_optional_deps(optional.iter().map(|s| s.to_string()).collect());
    db.build("game", &Default::default())
}

fn codes_of(b: &Build) -> Vec<&'static str> {
    b.diagnostics.iter().map(|d| d.code).collect()
}

#[test]
fn o_an_optional_dependencys_names_exist_only_inside_if_mod() {
    let Some(backend) = backend() else { return };
    let pumps = || {
        vec![provider(
            &backend,
            "pumps",
            &format!("pub enum Flow {{ low, high }}\n\n{PUMPS}"),
        )]
    };
    // Outside: P0621, a `needs` line included.
    let b = with_optional(
        &backend,
        "component Station {
    needs pump: Pump

    on use(by: Player) {
        pump.set_rate(2)
    }
}
",
        pumps(),
        &["pumps"],
    );
    assert!(codes_of(&b).contains(&"P0621"), "{:#?}", b.diagnostics);
    // Inside its block: no P0621, and the block runs when the engine says the mod
    // loaded (the engine's E2).
    let b = with_optional(
        &backend,
        "component Station {
    var found = 0

    on use(by: Player) {
        if mod pumps {
            let flow = Flow.high
            if flow == Flow.high {
                found += 1
            }
        } else {
            found = -1
        }
    }
}
",
        pumps(),
        &["pumps"],
    );
    let codes = codes_of(&b);
    assert!(!codes.contains(&"P0621"), "{:#?}", b.diagnostics);
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(b.linked.is_some(), "it links");
    // A required dependency's block always runs: a warning, and it builds.
    let b = with_optional(
        &backend,
        "component Station {
    var uses = 0

    on use(by: Player) {
        if mod pumps {
            uses += 1
        }
    }
}
",
        pumps(),
        &[],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(codes_of(&b).contains(&"P0623"), "{:#?}", b.diagnostics);
    assert!(b.linked.is_some(), "it links");
    // A mod that isn't a dependency: P0622.
    let b = with_optional(
        &backend,
        "component Station {
    var uses = 0

    on use(by: Player) {
        if mod valves {
            uses += 1
        }
    }
}
",
        pumps(),
        &["pumps"],
    );
    assert!(codes_of(&b).contains(&"P0622"), "{:#?}", b.diagnostics);
}

#[test]
fn t_a_dependencys_trait_is_asked_of_one_entity() {
    let Some(backend) = backend() else { return };
    let belts = || vec![belts(&backend, BELTS)];
    let b = dependent(
        &backend,
        "component Freezer {
    var frozen = 0

    on use(by: Player) {
        if let f = entity.Freezable? {
            f.freeze(2s)
            frozen += 1
        }
    }
}
",
        belts(),
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
    // A dependency's component is asked for as a trait's thing is [C2].
    let b = dependent(
        &backend,
        "component Freezer {
    var n = 0

    on use(by: Player) {
        if let c = entity.Conveyor? {
            n = 1
        }
    }
}
",
        belts(),
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    // A trait only its mod can name is neither a component nor a trait to ask for.
    let b = dependent(
        &backend,
        "component Freezer {\n    var n = 0\n\n    on use(by: Player) {\n        if let f = entity.Quiet? {\n            n = 1\n        }\n    }\n}\n",
        belts(),
    );
    assert!(
        errors(&b)
            .iter()
            .any(|(c, m)| *c == "P0229" && m.contains("is neither")),
        "{:#?}",
        errors(&b)
    );
}

/// `let golem: Prefab with Conveyor` names a dependency's component, declared to
/// the engine by its key in that mod's namespace; a var keeps one as `Conveyor?`
/// [M1; gaps-optionals].
#[test]
fn m1_a_prefab_and_a_var_name_a_dependencys_component() {
    let Some(backend) = backend() else { return };
    let belts = || vec![belts(&backend, BELTS)];
    let yard = |with: &str| {
        format!(
            "component Yard {{
    let belt: Prefab{with} = @game:goblin
    var kept: Conveyor? = none

    on use(by: Player) {{
        kept = world.spawn(belt, at: entity.position).Conveyor
        if let k = kept {{
            k.nudge(1)
        }}
    }}
}}
"
        )
    };
    let b = dependent(&backend, &yard(" with Conveyor"), belts());
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let decls = format!("{:?}", declared(&backend, &linked(b)));
    let plain = dependent(&backend, &yard(""), belts());
    let plain = format!("{:?}", declared(&backend, &linked(plain)));
    // The picker's requirement, by the dependency's key.
    let with = "(\"with\", List([Str(\"belts:conveyor\")]))";
    assert!(decls.contains(with), "{decls}");
    assert!(!plain.contains(with), "{plain}");
}

#[test]
fn e1_a_trait_event_is_heard_from_whatever_offers_it() {
    // `on Freezable.thawed(thing: Freezable)`: the trait's event, from whatever
    // offers it in any mod, the thing that raised it handed to the handler; and a
    // component offering the trait raises it with `emit` [X3; crossmod-1 E1].
    let Some(backend) = backend() else { return };
    let belts = || vec![belts(&backend, BELTS)];
    let b = dependent(
        &backend,
        "component Listener {
    var heard = 0

    on Freezable.thawed(thing: Freezable) {
        heard += 1
        thing.freeze(1s)
    }
}

component Ice: Freezable {
    var cold = 0s

    fn freeze(length: time) acts {
        cold = length
        emit thawed
    }
}
",
        belts(),
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let linked = b.linked.expect("it links");
    let names: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("patina.dispatch.Listener.trait.")
                && n.ends_with("::Freezable.thawed")),
        "the trait's event dispatched: {names:#?}"
    );
    assert!(
        names.contains(&"patina.emit_trait.Ice.thawed"),
        "the offerer raises the trait's event: {names:#?}"
    );
    // The thing is the event's one value, a `Freezable`.
    for (params, code) in [
        ("n: int", "P0503"),
        ("thing: Freezable, more: int", "P0502"),
    ] {
        let b = dependent(
            &backend,
            &format!(
                "component Listener {{\n    var heard = 0\n\n    on Freezable.thawed({params}) {{\n        heard += 1\n    }}\n}}\n"
            ),
            belts(),
        );
        assert!(
            errors(&b).iter().any(|(c, _)| *c == code),
            "{params}: {:#?}",
            errors(&b)
        );
    }
}

/// A provider that marks a struct's field and a trait's function `deprecated("…")`.
const OLD_CRATES: &str = "pub struct Crate {
    deprecated(\"use `items`\")
    count: int = 0
    items: int = 0
}

pub trait Freezable {
    deprecated(\"use `chill`\") fn freeze(length: time) acts
    fn chill(length: time) acts
}

pub component Conveyor: Freezable {
    var frozen_for = 0s

    fn freeze(length: time) acts {
        frozen_for = length
    }

    fn chill(length: time) acts {
        frozen_for = length
    }
}
";

#[test]
fn x6_a_deprecated_field_and_trait_function_are_warned_where_used() {
    // X6: `deprecated` on a struct's field and a trait's function, as on an item or
    // a component's member: on the surface, and a dependent's use warns (P0449).
    let Some(backend) = backend() else { return };
    let s = belts(&backend, OLD_CRATES);
    for line in [
        "deprecated(\"use `items`\")",
        "deprecated(\"use `chill`\") fn freeze(length: time) acts",
    ] {
        assert!(s.text.contains(line), "{line:?} in:\n{}", s.text);
    }
    let b = dependent(
        &backend,
        "component Freezer {
    var n = 0

    on use(by: Player) {
        let c = Crate(count: 2, items: 3)
        n = c.count + c.items
        if let f = entity.Freezable? {
            f.freeze(2s)
            f.chill(1s)
        }
    }
}

component Ice: Freezable {
    var cold = 0s

    fn freeze(length: time) acts {
        cold = length
    }

    fn chill(length: time) acts {
        cold = length
    }
}
",
        vec![s],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(
        b.linked.is_some(),
        "it links: what is deprecated still works"
    );
    let warned: Vec<(String, Option<String>)> = b
        .diagnostics
        .iter()
        .filter(|d| d.code == "P0449")
        .map(|d| (d.message.clone(), d.help.clone()))
        .collect();
    let named = |what: &str| {
        warned
            .iter()
            .filter(|(m, _)| m.starts_with(&format!("`{what}`")))
            .count()
    };
    // The field where a literal gives it and where it is read; the function where
    // it is called, not where `Ice` offers it.
    assert_eq!(named("count"), 2, "{warned:#?}");
    assert_eq!(named("freeze"), 1, "{warned:#?}");
    assert_eq!(named("items"), 0, "{warned:#?}");
    assert_eq!(named("chill"), 0, "{warned:#?}");
    assert_eq!(warned.len(), 3, "{warned:#?}");
    assert!(
        warned.iter().any(|(m, h)| m
            == "`count` is deprecated in `belts`: it goes in that mod's next major version"
            && h.as_deref() == Some("use `items`")),
        "{warned:#?}"
    );
    assert!(
        warned
            .iter()
            .any(|(m, h)| m.starts_with("`freeze`") && h.as_deref() == Some("use `chill`")),
        "{warned:#?}"
    );
    // The provider's own use is no warning.
    let mut db = Db::new(backend.clone());
    db.set_assets(assets());
    db.set_file(
        "scripts/belts.pta",
        format!(
            "{OLD_CRATES}\ncomponent Packer {{\n    var n = 0\n\n    on use(by: Player) {{\n        let c = Crate(count: 2)\n        n = c.count\n    }}\n}}\n"
        ),
    );
    let own = db.build("belts", &Default::default());
    assert!(
        !own.diagnostics.iter().any(|d| d.code == "P0449"),
        "{:#?}",
        own.diagnostics
    );
}

/// A dependency's `pub block`, named on a block a query found
/// (`thing.block?.Conveyor`) [X5]: inside `if mod` it builds; outside, it is
/// P0621, as the dependency's other names are.
#[test]
fn x5_a_dependencys_block_is_asked_of_a_found_block() {
    let Some(backend) = backend() else { return };
    let beltworks = || vec![beltworks_surface()];
    let nova = |inside: bool| {
        let lp = "for thing in world.all(Freezable, within: 6m, of: entity.position) {
            if let belt = thing.block?.Conveyor {
                play_cue(@game:arrow_shot, at: belt.position)
            }
        }";
        let body = if inside {
            format!("if mod beltworks {{\n        {lp}\n        }}")
        } else {
            lp.to_string()
        };
        format!("component FrostNova {{\n    on use(by: Player) {{\n        {body}\n    }}\n}}\n")
    };
    let b = with_optional(&backend, &nova(true), beltworks(), &["beltworks"]);
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(b.linked.is_some(), "it links");
    let b = with_optional(&backend, &nova(false), beltworks(), &["beltworks"]);
    assert!(
        b.diagnostics
            .iter()
            .any(|d| d.code == "P0621" && d.message.contains("`Conveyor`")),
        "{:#?}",
        b.diagnostics
    );
}

/// beltworks' surface: its trait, and its conveyor block, whose type's key it names
/// (`yard:belt_segment`: neither its namespace nor its name's).
fn beltworks_surface() -> patina_sema::Interface {
    keyed_surface("beltworks", Some("yard:belt_segment"))
}

/// The surface of `module`: the trait `Freezable` and `pub block Conveyor`, keyed
/// `key` (none: a surface written before blocks' keys were).
fn keyed_surface(module: &str, key: Option<&str>) -> patina_sema::Interface {
    let key = key.map_or(String::new(), |k| format!("    // key {k}\n"));
    patina_sema::Interface {
        module: module.into(),
        text: format!(
            "pub trait Freezable {{\n    fn freeze(duration: time) acts\n}}\n\npub block Conveyor: Freezable {{\n{key}}}\n"
        ),
        namespace: Some("belts".into()),
    }
}

/// `FrostNova`, asking each thing it finds whether it is a `name`, after `head`.
fn nova(head: &str, name: &str) -> String {
    format!(
        "{head}component FrostNova {{
    on use(by: Player) {{
        for thing in world.all(Freezable, within: 6m, of: entity.position) {{
            if let belt = thing.block?.{name} {{
                play_cue(@game:arrow_shot, at: belt.position)
            }}
        }}
    }}
}}
"
    )
}

/// Whether `b` linked, comparing a found block's offer with `key`'s.
fn compares_with(b: &Build, key: &str) -> bool {
    let id = patina_manifold::blocks::block_offer_id(key) as i64;
    let linked = b.linked.as_ref().expect("it links");
    format!("{:?}", linked.pir).contains(&format!("I64({id})"))
}

/// The found block asks its type by the offer id of the key the dependency's
/// surface names: what the engine declares a block type's offers under.
#[test]
fn x5_a_dependencys_block_is_keyed_as_its_surface_says() {
    let Some(backend) = backend() else { return };
    let b = dependent(&backend, &nova("", "Conveyor"), vec![beltworks_surface()]);
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(compares_with(&b, "yard:belt_segment"), "the surface's key");
    assert!(
        !compares_with(&b, "belts:conveyor"),
        "not a key made from names"
    );
}

/// A dependency's surface that names no key for its block (written before
/// surfaces did): asking a found block whether it is one says so [X5].
#[test]
fn x5_a_block_its_surface_names_no_key_for_is_refused() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        &nova("", "Conveyor"),
        vec![keyed_surface("beltworks", None)],
    );
    assert!(
        errors(&b).iter().any(|(c, m)| *c == "P0438"
            && m == "`beltworks` doesn't say which block type its `Conveyor` is."),
        "{:#?}",
        b.diagnostics
    );
}

/// Two dependencies with a `pub block Conveyor`: written bare it is P0609, as a
/// component's or a type's name two dependencies share is; an `import` says which
/// [X1, X5].
#[test]
fn x5_a_block_name_two_dependencies_share_says_which() {
    let Some(backend) = backend() else { return };
    let two = || {
        vec![
            beltworks_surface(),
            // Its own trait: only the block's name is shared.
            {
                let mut s = keyed_surface("rollers", Some("rollers:conveyor"));
                s.text = s.text.replace("Freezable", "Rollable");
                s
            },
        ]
    };
    let b = dependent(&backend, &nova("", "Conveyor"), two());
    assert!(
        errors(&b).iter().any(|(c, m)| *c == "P0609"
            && m.contains("`Conveyor` is a block type of both `beltworks` and `rollers`")),
        "{:#?}",
        b.diagnostics
    );
    let b = dependent(
        &backend,
        &nova("import rollers.Conveyor as Roller\n\n", "Roller"),
        two(),
    );
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(compares_with(&b, "rollers:conveyor"), "the one imported");
    assert!(!compares_with(&b, "yard:belt_segment"), "not the other");
}

/// A block type two dependencies share, named by its mod in the found block's
/// question (`thing.block?.rollers.Conveyor`), as P0609's fix says: that mod's,
/// asked by its key. A mod with no such block, or a name that is no mod's, says so
/// [X1, X5; the owner's decision, 2026-12-04].
#[test]
fn x5_a_shared_block_name_is_said_by_its_mod() {
    let Some(backend) = backend() else { return };
    let two = || {
        vec![beltworks_surface(), {
            let mut s = keyed_surface("rollers", Some("rollers:conveyor"));
            s.text = s.text.replace("Freezable", "Rollable");
            s
        }]
    };
    let b = dependent(&backend, &nova("", "rollers.Conveyor"), two());
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(
        compares_with(&b, "rollers:conveyor"),
        "the one its mod names"
    );
    assert!(!compares_with(&b, "yard:belt_segment"), "not the other");
    let b = dependent(&backend, &nova("", "beltworks.Conveyor"), two());
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(compares_with(&b, "yard:belt_segment"), "beltworks' own key");
    assert!(!compares_with(&b, "rollers:conveyor"), "not the other");
    // Its mod's name with no `pub block` of that name.
    let b = dependent(&backend, &nova("", "rollers.Belt"), two());
    assert_eq!(
        errors(&b),
        vec![("P0438", "`rollers` has no block type `Belt`.".to_string())],
    );
    // A dependency named by its mod where only one has the block: the same.
    let b = dependent(
        &backend,
        &nova("", "beltworks.Conveyor"),
        vec![beltworks_surface()],
    );
    assert!(errors(&b).is_empty(), "{:#?}", b.diagnostics);
    assert!(compares_with(&b, "yard:belt_segment"));
}

/// A provider of a `pub component Gauge`, its `level` starting at `level`.
fn gauges(level: i64) -> String {
    format!(
        "pub component Gauge {{
    pub var level = {level}

    pub fn bump() {{
        level += 1
    }}
}}
"
    )
}

/// The names of what `b` calls of other mods (its `calls.uses`).
fn uses(backend: &Arc<Backend>, b: Build) -> Vec<String> {
    let linked = b.linked.expect("it links");
    let decls = declared(backend, &linked);
    items(at(&decls, "calls.uses"))
        .iter()
        .map(|u| text(at(u, "name")).to_string())
        .collect()
}

/// A component two dependencies share, named by its mod on an entity
/// (`by.belta.Gauge`), as P0609's fix says: that mod's, read, called and asked for
/// (`by.rollers.Gauge?`) [X1; the owner's decision, 2026-12-05].
#[test]
fn x1_a_component_two_dependencies_share_is_named_by_its_mod_on_an_entity() {
    let Some(backend) = backend() else { return };
    let two = || {
        vec![
            provider(&backend, "belta", &gauges(3)),
            provider(&backend, "rollers", &gauges(5)),
        ]
    };
    let b = dependent(
        &backend,
        "component Reader {
    var got = 0
    var kept: rollers.Gauge? = none

    on use(by: Entity with belta.Gauge) {
        got = by.belta.Gauge.level
        by.belta.Gauge.bump()
        if let g = by.rollers.Gauge? {
            got += g.level
            kept = g
        }
    }
}
",
        two(),
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let used = uses(&backend, b);
    assert!(
        used.iter().any(|u| u == "belta::Gauge.bump"),
        "belta's bump: {used:?}"
    );
    assert!(
        !used.iter().any(|u| u == "rollers::Gauge.bump"),
        "not rollers': {used:?}"
    );
    assert!(
        used.iter().any(|u| u.starts_with("belta::Gauge."))
            && used
                .iter()
                .any(|u| u.starts_with("rollers::Gauge.") && u != "rollers::Gauge.bump"),
        "each mod's level read through its own function: {used:?}"
    );
    // Written bare, it is still the clash.
    let b = dependent(
        &backend,
        "component Reader {
    var got = 0

    on use(by: Entity) {
        if let g = by.Gauge? {
            got = 1
        }
    }
}
",
        two(),
    );
    assert_eq!(
        errors(&b).into_iter().map(|(c, _)| c).collect::<Vec<_>>(),
        vec!["P0229"],
        "{:#?}",
        b.diagnostics
    );
}

/// A mod named on an entity with no `pub component` of that name is P0438, read or
/// asked for; a mod's own component is named by its own name too.
#[test]
fn x1_a_mod_named_on_an_entity_with_no_such_component_is_p0438() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "component Reader {
    var got = 0

    on use(by: Entity) {
        got = by.belta.Gage.level
        if let g = by.belta.Gage? {
            got = 2
        }
    }
}
",
        vec![provider(&backend, "belta", &gauges(3))],
    );
    assert_eq!(
        errors(&b),
        vec![
            ("P0438", "`belta` has no component `Gage`.".to_string()),
            ("P0438", "`belta` has no component `Gage`.".to_string()),
        ],
    );
    let b = dependent(
        &backend,
        "component Reader {
    var got = 0

    on use(by: Entity with Reader) {
        got = by.game.Reader.got
    }
}
",
        vec![provider(&backend, "belta", &gauges(3))],
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
}

/// A trait's provider: `Shiny`, whose function gives a number.
const SHINE: &str = "pub trait Shiny {
    fn shine() -> int
}
";

/// A glue mod offers a trait for a dependency's `pub block` (`extend
/// beltworks.Conveyor: Shiny`), as for a dependency's component: under the block
/// type's offer id, the key its surface names, called through the mod's block export,
/// `self` the block as a search finds it [X3; the owner's decision, 2026-12-05].
#[test]
fn g_a_glue_mod_offers_a_trait_for_a_dependencys_block_type() {
    let Some(backend) = backend() else { return };
    let surfaces = || vec![beltworks_surface(), provider(&backend, "sheen", SHINE)];
    for written in ["Conveyor", "beltworks.Conveyor"] {
        let b = dependent(
            &backend,
            &format!(
                "extend {written}: Shiny {{
    fn shine() -> int {{
        if let belt = self.beltworks.Conveyor {{
            return round(belt.position.y / 1m)
        }}
        return 0
    }}
}}
"
            ),
            surfaces(),
        );
        assert!(errors(&b).is_empty(), "{written}: {:#?}", errors(&b));
        let linked = b.linked.expect("it links");
        // The offer is the block type's, by the key beltworks' surface names.
        let decls = declared(&backend, &linked);
        let offers = items(at(&decls, "calls.offers"));
        let conveyor = patina_manifold::blocks::block_offer_id("yard:belt_segment");
        assert!(
            offers.iter().any(|o| uint(at(o, "component")) == conveyor),
            "{written}: {offers:?}"
        );
        let functions = items(at(&decls, "calls.functions"));
        let shine = functions
            .iter()
            .find(|f| text(at(f, "name")) == "game::Conveyor.shine")
            .unwrap_or_else(|| panic!("{written}: {functions:?}"));
        // It holds nothing of its own on the block.
        assert!(items(at(shine, "access.writes")).is_empty(), "{shine:?}");
        // Called on a cell, through the mod's block export.
        let pir = format!("{:?}", linked.pir);
        assert!(pir.contains("patina.export.block_call"), "{written}");
        assert!(
            pir.contains("patina.block_offer.Conveyor.shine"),
            "{written}"
        );
    }
}

/// Inside a glue on a dependency's block type there is no entity: a found block's
/// `self.cell` is where it is, a `BlockPos` (`world.set_block` takes it), and a bare
/// `play_cue(…, at:)` reaches the world, as it would from an entity, through the
/// host's sound at a place [A6; the owner's decision, 2026-12-05]. A function that
/// acts on an entity is still no block's (P0438), and `.cell` is no function.
#[test]
fn g_a_glue_on_a_block_has_its_cell_and_plays_a_cue_at_a_place() {
    let Some(backend) = backend() else { return };
    const FLARE: &str = "pub trait Flares {
    fn flare() acts
}
";
    let surfaces = || {
        vec![
            beltworks_surface(),
            provider(&backend, "sheen", SHINE),
            provider(&backend, "flaring", FLARE),
        ]
    };
    let b = dependent(
        &backend,
        "extend Conveyor: Shiny {
    fn shine() -> int {
        let at: BlockPos = self.cell
        if let belt = self.beltworks.Conveyor {
            return belt.cell.y * 10 + at.above.y
        }
        return 0
    }
}

extend Conveyor: Flares {
    fn flare() acts {
        play_cue(@game:arrow_shot, at: self.position)
        world.tell(\"A conveyor at {self.cell.y} flares.\")
    }
}
",
        surfaces(),
    );
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    let linked = b.linked.expect("it links");
    let pir = format!("{:?}", linked.pir);
    assert!(
        pir.contains("patina.host.play_cue"),
        "the world's sound at a place"
    );
    assert!(
        linked
            .manifold()
            .contract_toml
            .contains("name = \"play-sound\"")
            || linked.manifold().contract_toml.contains("play_sound")
            || linked.manifold().contract_toml.contains("play-sound"),
        "{}",
        linked.manifold().contract_toml
    );

    // An entity's own function is still no block's; `.cell` is no function.
    let got = errors(&dependent(
        &backend,
        "extend Conveyor: Flares {
    fn flare() acts {
        make_noise(3)
    }
}
",
        surfaces(),
    ));
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].0, "P0438", "{got:#?}");
    assert_eq!(got[0].1, "A block has no `make_noise`.");
}

/// What a glue mod's `extend` of a dependency's block names and writes: a block no
/// dependency gives (P0424), one whose surface names no key (P0424), the trait's
/// function (P0425), and the block's state, which stays its own mod's (P0438).
#[test]
fn g_a_glue_mod_names_a_dependencys_pub_block_and_writes_the_trait() {
    let Some(backend) = backend() else { return };
    let codes = |text: &str, surface: patina_sema::Interface| -> Vec<(&'static str, String)> {
        errors(&dependent(
            &backend,
            text,
            vec![surface, provider(&backend, "sheen", SHINE)],
        ))
    };
    let shine = |name: &str, body: &str| {
        format!("extend {name}: Shiny {{\n    fn shine() -> int {{\n        {body}\n    }}\n}}\n")
    };
    assert_eq!(
        codes(&shine("beltworks.Belt", "return 1"), beltworks_surface()),
        vec![(
            "P0424",
            "`beltworks` gives no `pub component Belt` or `pub block Belt`".to_string()
        )],
    );
    let got = codes(
        &shine("Conveyor", "return 1"),
        keyed_surface("beltworks", None),
    );
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].0, "P0424", "{got:#?}");
    assert!(got[0].1.contains("key"), "{got:#?}");
    assert_eq!(
        codes("extend Conveyor: Shiny {\n}\n", beltworks_surface())
            .into_iter()
            .map(|(c, _)| c)
            .collect::<Vec<_>>(),
        vec!["P0425"],
    );
    assert_eq!(
        codes(
            &shine("Conveyor", "if self.frozen { return 1 }\n        return 0"),
            beltworks_surface()
        )
        .into_iter()
        .map(|(c, _)| c)
        .collect::<Vec<_>>(),
        vec!["P0438"],
    );
}

/// A dependency's component is no parameter's type: the parameter takes the entity
/// that carries it [the owner's decision, 2026-12-05].
#[test]
fn a_dependencys_component_is_no_parameters_type() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "fn level(g: Gauge) -> int => 1

component Reader {
    var got = 0
}
",
        vec![provider(&backend, "belta", &gauges(3))],
    );
    let got = errors(&b);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(got[0].0, "P0201");
    assert!(got[0].1.contains("`belta`'s component"), "{got:#?}");
    let help = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .and_then(|d| d.help.clone())
        .unwrap_or_default();
    assert!(help.contains("Entity with Gauge"), "{help}");
}
