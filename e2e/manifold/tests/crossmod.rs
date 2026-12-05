//! crossmod-1 end to end: calls between mods that carry lists and maps, a call that
//! fails (only it undone, its error the caller's to handle), and a dependency's
//! component's trait event heard through `needs`.
//!
//! Two mods: the provider (`patina-e2e-vault`, a `pub component Vault` offering a
//! trait with an event) and the game's (`patina-e2e-clerk`, which depends on it: a
//! `Clerk` that calls the vault when used and hears its trait's event).
//!
//! A trait's function that can fail, offered by one mod and called through the trait
//! by another: its failure crosses as its error's value (crossmod-1 T).
//!
//! And a glue mod (crossmod-1 G): `patina-e2e-glue` offers the vault's trait for
//! `patina-e2e-pump`'s component, and a fourth mod's search by the trait finds the
//! pump through it.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

const VAULT: &str = "patina-e2e-vault";
const CLERK: &str = "patina-e2e-clerk";
const PACK: &str = "patina-e2e-vault-holders";
const PUMP: &str = "patina-e2e-pump";
const GLUE: &str = "patina-e2e-glue";
const POKER: &str = "patina-e2e-poker";

fn a_mod(dir: &std::path::Path, id: &str, deps: &str, script: &str) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{id}\"
name = \"{id}\"
display_name = \"{id}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{}.component.wasm\"
data_format = 1

[deps]
{deps}
[runtime]
memory = \"scratch\"
",
            id.replace('-', "_")
        ),
    );
    write(dir, "scripts/main.pta", script);
}

#[test]
fn a_call_between_mods_fails_carries_lists_and_its_trait_event_is_heard() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(
        &vault,
        VAULT,
        "",
        "pub enum Short { empty, few(left: int) }

pub trait Watched {
    fn poke() acts
    event changed()
}

pub component Vault: Watched {
    sync var stock = 3
    sync var taken = 0

    fn poke() acts {
        emit changed
    }

    pub fn take(n: int) -> int fails Short {
        taken += 1
        if n > stock {
            fail .few(stock)
        }
        stock -= n
        emit changed
        return n
    }

    pub fn tally(of: [int]) -> [string: int] {
        var out: [string: int] = [:]
        var sum = 0
        for x in of {
            sum += x
        }
        out[\"sum\"] = sum
        out[\"count\"] = of.count
        return out
    }
}
",
    );
    let clerk = tmp.path().join(CLERK);
    a_mod(
        &clerk,
        CLERK,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Clerk {
    needs vault: Vault
    sync var got = 0
    sync var short = 0
    sync var sum = 0
    sync var changes = 0

    on use(user: Entity) {
        got = vault.take(2) ?? -1
        match vault.take(9) {
            n: int => { got += n }
            .few(left) => { short = left }
            else => { short = -1 }
        }
        let t = vault.tally([4, 5, 6])
        sum = t[\"sum\", or: 0] * 10 + t[\"count\", or: 0]
    }

    on vault.changed {
        changes += 1
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&clerk, std::slice::from_ref(&vault))
        .build()
        .expect("the clerk builds against it");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/desk.ron",
        &format!(
            "Archetype(id: \"{PACK}:desk\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{CLERK}:clerk\": (),
        \"{CLERK}:clerk--public\": (),
        \"{VAULT}:vault\": (),
        \"{VAULT}:vault--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&clerk)
        .with_dev_mod(&vault)
        .with_dev_mod(&players)
        .boot()
        .expect("the two mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let desk = support::spawn(&mut server, &format!("{PACK}:desk"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, desk);
    server.step_with(&mut [&mut ada], 4).unwrap();
    // The vault: the first take went through (3 - 2 = 1 left, one take counted);
    // the second failed, and its `taken += 1` was undone with it.
    let vault_vars = ints(&support::part(
        &mut server,
        desk,
        &format!("{VAULT}:vault--public"),
    ));
    assert_eq!(
        vault_vars,
        [1, 1],
        "stock and taken: only the failed call undone"
    );
    // The clerk: got the first, read the failure's `left`, read the tally, and heard
    // the trait's event the successful take raised.
    let clerk_vars = ints(&support::part(
        &mut server,
        desk,
        &format!("{CLERK}:clerk--public"),
    ));
    assert_eq!(
        clerk_vars,
        [2, 1, 153, 1],
        "got, short, sum and count, and the trait event heard once"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

const VAULT_SCRIPT: &str = "pub trait Watched {
    fn poke() acts
    event changed()
}

pub component Vault: Watched {
    sync var pokes = 0

    fn poke() acts {
        pokes += 1
    }
}
";

const ROSTER: &str = "patina-e2e-roster";
const CALLER: &str = "patina-e2e-caller";
const SEATS: &str = "patina-e2e-seats";

/// lists-seams S1: the world's players and lists of entities handed to another mod's
/// `pub fn` and given back. The roster counts what it is given and gives the same
/// entities back, a map keyed by entities and a players' map's sum.
#[test]
fn lists_of_entities_and_players_cross_a_call() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let roster = tmp.path().join(ROSTER);
    a_mod(
        &roster,
        ROSTER,
        "",
        "pub struct Seat {
    who: Entity
    row: int
}

pub component Roster {
    sync var counted = 0

    pub fn count(of: [Entity]) -> int {
        counted = of.count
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
        for p, n in of {
            sum += n
        }
        return sum
    }
}
",
    );
    let caller = tmp.path().join(CALLER);
    a_mod(
        &caller,
        CALLER,
        &format!("{ROSTER} = \"^0.1\"\n"),
        "component Caller {
    needs roster: Roster
    sync var counted = 0
    sync var same = 0
    sync var row = 0
    sync var players = 0
    sync var points = 0

    on use(user: Entity) {
        counted = roster.count([user, entity, user])
        let back = roster.echo([user, entity])
        if let a = back.first {
            if a == user { same += 1 }
        }
        if let z = back.last {
            if z == entity { same += 10 }
        }
        let seats = roster.seated([Seat(who: entity, row: 7), Seat(who: user, row: 3)])
        row = seats[entity, or: 0] * 10 + seats[user, or: 0]
        let here = roster.here(user.players)
        players = here.count
        var scores: [Player: int] = [:]
        for p in here {
            scores[p] = 5
        }
        points = roster.scores(scores)
    }
}
",
    );
    Session::open(&roster, &[])
        .build()
        .expect("the roster builds");
    Session::open(&caller, std::slice::from_ref(&roster))
        .build()
        .expect("the caller builds against it");

    let players = tmp.path().join(SEATS);
    player_pack(&players, SEATS, &[], false);
    write(
        &players,
        "data/archetypes/desk.ron",
        &format!(
            "Archetype(id: \"{SEATS}:desk\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{CALLER}:caller\": (),
        \"{CALLER}:caller--public\": (),
        \"{ROSTER}:roster\": (),
        \"{ROSTER}:roster--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&caller)
        .with_dev_mod(&roster)
        .with_dev_mod(&players)
        .boot()
        .expect("the two mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let desk = support::spawn(&mut server, &format!("{SEATS}:desk"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, desk);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let roster_vars = ints(&support::part(
        &mut server,
        desk,
        &format!("{ROSTER}:roster--public"),
    ));
    assert_eq!(roster_vars, [3], "the roster counted three entities");
    let caller_vars = ints(&support::part(
        &mut server,
        desk,
        &format!("{CALLER}:caller--public"),
    ));
    assert_eq!(
        caller_vars,
        [3, 11, 73, 1, 5],
        "counted, the same entities back in order, the seats' map, ada as the world's \
         one player, and the players' map's sum"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

const HEATER: &str = "patina-e2e-heater";
const COAL: &str = "patina-e2e-coal";
const KETTLE: &str = "patina-e2e-kettle";
const HEARTH: &str = "patina-e2e-hearth";

/// lists-seams S2: things handed to another mod's `pub fn` and given back. The heater
/// declares `Warm` and offers it on its stove; the coal mod offers it too. The kettle,
/// whose things are wide (it keeps them past the tick), finds both, hands them to the
/// heater's hub, which warms each (its own stove directly, the coal through the
/// host), and warms the things it is given back.
#[test]
fn things_cross_a_call() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let heater = tmp.path().join(HEATER);
    a_mod(
        &heater,
        HEATER,
        "",
        "pub trait Warm {
    fn warm(by: int) acts
}

pub component Stove: Warm {
    sync var heat = 0

    fn warm(by: int) acts {
        heat += by
    }
}

pub component Hub {
    sync var calls = 0

    pub fn warm_all(of: [Warm], by: int) -> int {
        calls += 1
        for t in of {
            t.warm(by)
        }
        return of.count
    }

    pub fn one(t: Warm) -> [Warm] {
        calls += 1
        t.warm(1)
        return [t, t]
    }

    pub fn maybe(t: Warm?) -> Warm? {
        calls += 1
        return t
    }
}
",
    );
    let coal = tmp.path().join(COAL);
    a_mod(
        &coal,
        COAL,
        &format!("{HEATER} = \"^0.1\"\n"),
        "component Coal: Warm {
    sync var heat = 0

    fn warm(by: int) acts {
        heat += by
    }
}
",
    );
    let kettle = tmp.path().join(KETTLE);
    a_mod(
        &kettle,
        KETTLE,
        &format!("{HEATER} = \"^0.1\"\n"),
        "component Kettle {
    needs hub: Hub
    sync var counted = 0
    sync var back = 0
    sync var some = 0
    var kept: [Warm] = []

    on use(user: Entity) {
        kept = world.all(Warm)
        counted = hub.warm_all(kept, by: 5)
        if let t = kept.first {
            let two = hub.one(t)
            back = two.count
            for w in two {
                w.warm(100)
            }
        }
        if let m = hub.maybe(kept.first) {
            some = 1
        }
    }
}
",
    );
    Session::open(&heater, &[])
        .build()
        .expect("the heater builds");
    Session::open(&coal, std::slice::from_ref(&heater))
        .build()
        .expect("the coal builds against it");
    Session::open(&kettle, std::slice::from_ref(&heater))
        .build()
        .expect("the kettle builds against it");

    let players = tmp.path().join(HEARTH);
    player_pack(&players, HEARTH, &[], false);
    write(
        &players,
        "data/archetypes/hearth.ron",
        &format!(
            "Archetype(id: \"{HEARTH}:hearth\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{KETTLE}:kettle\": (),
        \"{KETTLE}:kettle--public\": (),
        \"{HEATER}:stove\": (),
        \"{HEATER}:stove--public\": (),
        \"{HEATER}:hub\": (),
        \"{HEATER}:hub--public\": (),
        \"{COAL}:coal\": (),
        \"{COAL}:coal--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&kettle)
        .with_dev_mod(&heater)
        .with_dev_mod(&coal)
        .with_dev_mod(&players)
        .boot()
        .expect("the four mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let hearth = support::spawn(&mut server, &format!("{HEARTH}:hearth"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, hearth);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let mut part = |name: &str| ints(&support::part(&mut server, hearth, name));
    let kettle_vars = part(&format!("{KETTLE}:kettle--public"));
    assert_eq!(
        kettle_vars,
        [2, 2, 1],
        "both things counted, one given back twice, an optional thing back"
    );
    let hub_vars = part(&format!("{HEATER}:hub--public"));
    assert_eq!(hub_vars, [3], "the hub was called three times");
    let stove = part(&format!("{HEATER}:stove--public"));
    let coal_heat = part(&format!("{COAL}:coal--public"));
    let mut heats = [stove[0], coal_heat[0]];
    heats.sort();
    assert_eq!(
        heats,
        [5, 206],
        "each warmed by 5; the first also by 1 in the hub and twice by 100 when it came back"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

const BELLOWS: &str = "patina-e2e-bellows";

/// lists-seams S6: a loop that only warms each thing it finds is one `call-each` for
/// other mods' things and a direct call for the mod's own, in list order. The
/// bellows offers `Warm` itself (its ember) beside the heater's stove and the coal.
#[test]
fn a_loop_of_trait_calls_is_one_call_each() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let heater = tmp.path().join(HEATER);
    a_mod(
        &heater,
        HEATER,
        "",
        "pub trait Warm {
    fn warm(by: int) acts
}

pub component Stove: Warm {
    sync var heat = 0

    fn warm(by: int) acts {
        heat += by
    }
}
",
    );
    let coal = tmp.path().join(COAL);
    a_mod(
        &coal,
        COAL,
        &format!("{HEATER} = \"^0.1\"\n"),
        "component Coal: Warm {
    sync var heat = 0

    fn warm(by: int) acts {
        heat += by
    }
}
",
    );
    let bellows = tmp.path().join(BELLOWS);
    a_mod(
        &bellows,
        BELLOWS,
        &format!("{HEATER} = \"^0.1\"\n"),
        "component Ember: Warm {
    sync var heat = 0

    fn warm(by: int) acts {
        heat += by
    }

    on use(user: Entity) {
        let by = 7
        for w in world.all(Warm) {
            w.warm(by)
        }
    }
}
",
    );
    Session::open(&heater, &[])
        .build()
        .expect("the heater builds");
    for m in [&coal, &bellows] {
        Session::open(m, std::slice::from_ref(&heater))
            .build()
            .expect("it builds against the heater");
    }

    let players = tmp.path().join(HEARTH);
    player_pack(&players, HEARTH, &[], false);
    write(
        &players,
        "data/archetypes/hearth.ron",
        &format!(
            "Archetype(id: \"{HEARTH}:hearth\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{BELLOWS}:ember\": (),
        \"{BELLOWS}:ember--public\": (),
        \"{HEATER}:stove\": (),
        \"{HEATER}:stove--public\": (),
        \"{COAL}:coal\": (),
        \"{COAL}:coal--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&bellows)
        .with_dev_mod(&heater)
        .with_dev_mod(&coal)
        .with_dev_mod(&players)
        .boot()
        .expect("the four mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let hearth = support::spawn(&mut server, &format!("{HEARTH}:hearth"), at);
    let second = support::spawn(&mut server, &format!("{HEARTH}:hearth"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, hearth);
    server.step_with(&mut [&mut ada], 4).unwrap();
    for e in [hearth, second] {
        for part in [
            format!("{BELLOWS}:ember--public"),
            format!("{HEATER}:stove--public"),
            format!("{COAL}:coal--public"),
        ] {
            let vars = ints(&support::part(&mut server, e, &part));
            assert_eq!(vars, [7], "{part} warmed once by 7");
        }
    }
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

const LEDGER: &str = "patina-e2e-ledger";
const SCRIBE: &str = "patina-e2e-scribe";
const DESKS: &str = "patina-e2e-desks";

/// lists-seams S3: a struct's trait value handed to another mod's `pub fn`, alone and
/// in a list. The ledger declares `Goal` and its struct `Collect`; the scribe makes
/// `Collect`s and hands them over, gets two back as a `[Goal]` (the ledger's `pair`)
/// and hands that list back; the ledger calls each through the trait.
#[test]
fn trait_values_cross_a_call() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let ledger = tmp.path().join(LEDGER);
    a_mod(
        &ledger,
        LEDGER,
        "",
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
    sync var seen = 0

    pub fn goal_of(t: Goal) -> int {
        seen += 1
        return t.goal()
    }

    pub fn total(of: [Goal]) -> int {
        seen += 1
        var sum = 0
        for t in of {
            sum += t.goal()
        }
        return sum
    }

    pub fn pair(a: Goal, b: Goal) -> [Goal] {
        return [a, b]
    }
}
",
    );
    let scribe = tmp.path().join(SCRIBE);
    a_mod(
        &scribe,
        SCRIBE,
        &format!("{LEDGER} = \"^0.1\"\n"),
        "component Scribe {
    needs book: Book
    sync var one = 0
    sync var sum = 0

    on use(user: Entity) {
        one = book.goal_of(Collect(n: 3))
        let all = book.pair(Collect(n: 3), b: Collect(n: 4))
        sum = book.total(all)
    }
}
",
    );
    Session::open(&ledger, &[])
        .build()
        .expect("the ledger builds");
    Session::open(&scribe, std::slice::from_ref(&ledger))
        .build()
        .expect("the scribe builds against it");

    let players = tmp.path().join(DESKS);
    player_pack(&players, DESKS, &[], false);
    write(
        &players,
        "data/archetypes/desk.ron",
        &format!(
            "Archetype(id: \"{DESKS}:desk\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{SCRIBE}:scribe\": (),
        \"{SCRIBE}:scribe--public\": (),
        \"{LEDGER}:book\": (),
        \"{LEDGER}:book--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&scribe)
        .with_dev_mod(&ledger)
        .with_dev_mod(&players)
        .boot()
        .expect("the three mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let desk = support::spawn(&mut server, &format!("{DESKS}:desk"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, desk);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let scribe_vars = ints(&support::part(
        &mut server,
        desk,
        &format!("{SCRIBE}:scribe--public"),
    ));
    assert_eq!(
        scribe_vars,
        [30, 70],
        "one task's goal, and the list's goals summed by the ledger"
    );
    let book_vars = ints(&support::part(
        &mut server,
        desk,
        &format!("{LEDGER}:book--public"),
    ));
    assert_eq!(book_vars, [2], "the ledger was called twice");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

#[test]
fn a_glue_mod_offers_a_trait_for_another_mods_component() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(&vault, VAULT, "", VAULT_SCRIPT);
    let pump = tmp.path().join(PUMP);
    a_mod(
        &pump,
        PUMP,
        "",
        "pub component Pump {
    pub sync var rate = 1

    pub fn set_rate(r: int) {
        rate = r
    }
}
",
    );
    // The glue depends on both, and offers the vault's trait for the pump.
    let glue = tmp.path().join(GLUE);
    a_mod(
        &glue,
        GLUE,
        &format!("{VAULT} = \"^0.1\"\n{PUMP} = \"^0.1\"\n"),
        "extend Pump: Watched {
    fn poke() acts {
        self.set_rate(self.rate + 6)
    }
}
",
    );
    // The poker knows only the trait.
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Poker {
    sync var found = 0

    on use(user: Entity) {
        for w in world.all(Watched) {
            found += 1
            w.poke()
        }
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&pump, &[]).build().expect("the pump builds");
    Session::open(&glue, &[vault.clone(), pump.clone()])
        .build()
        .expect("the glue builds against both");
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds against the vault");

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{POKER}:poker\": (),
        \"{POKER}:poker--public\": (),
        \"{VAULT}:vault\": (),
        \"{VAULT}:vault--public\": (),
        \"{PUMP}:pump\": (),
        \"{PUMP}:pump--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&poker)
        .with_dev_mod(&vault)
        .with_dev_mod(&pump)
        .with_dev_mod(&glue)
        .with_dev_mod(&players)
        .boot()
        .expect("the four mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    // The search found the vault (its own offer) and the pump (the glue's), and
    // poked each.
    let poker_vars = ints(&support::part(
        &mut server,
        rig,
        &format!("{POKER}:poker--public"),
    ));
    assert_eq!(poker_vars, [2], "the vault and the pump found by the trait");
    let vault_vars = ints(&support::part(
        &mut server,
        rig,
        &format!("{VAULT}:vault--public"),
    ));
    assert_eq!(vault_vars, [1], "the vault's own offer ran");
    let pump_vars = ints(&support::part(
        &mut server,
        rig,
        &format!("{PUMP}:pump--public"),
    ));
    assert_eq!(
        pump_vars,
        [7],
        "the glue's offer ran on the pump, through its surface"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// Two glue mods offering one trait for one component type (dec: "each type offers a
/// trait once per server; clashes are refused at load", the engine's E5): the mod later
/// in load order is refused, named with the other, and the first offer keeps working.
#[test]
fn a_second_glue_mods_clashing_offer_is_refused_at_load() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(&vault, VAULT, "", VAULT_SCRIPT);
    let pump = tmp.path().join(PUMP);
    a_mod(
        &pump,
        PUMP,
        "",
        "pub component Pump {
    pub sync var rate = 1

    pub fn set_rate(r: int) {
        rate = r
    }
}
",
    );
    let deps = format!("{VAULT} = \"^0.1\"\n{PUMP} = \"^0.1\"\n");
    let glue = tmp.path().join(GLUE);
    a_mod(
        &glue,
        GLUE,
        &deps,
        "extend Pump: Watched {
    fn poke() acts {
        self.set_rate(self.rate + 6)
    }
}
",
    );
    const GLUE_TOO: &str = "patina-e2e-glue-too";
    let glue_too = tmp.path().join(GLUE_TOO);
    a_mod(
        &glue_too,
        GLUE_TOO,
        &deps,
        "extend Pump: Watched {
    fn poke() acts {
        self.set_rate(self.rate + 100)
    }
}
",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Poker {
    sync var found = 0

    on use(user: Entity) {
        for w in world.all(Watched) {
            found += 1
            w.poke()
        }
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&pump, &[]).build().expect("the pump builds");
    for g in [&glue, &glue_too] {
        Session::open(g, &[vault.clone(), pump.clone()])
            .build()
            .expect("each glue builds against both");
    }
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds against the vault");
    let names = [
        format!("{POKER}:poker"),
        format!("{POKER}:poker--public"),
        format!("{VAULT}:vault"),
        format!("{VAULT}:vault--public"),
        format!("{PUMP}:pump"),
        format!("{PUMP}:pump--public"),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let (pump_public, poker_public) = (
        format!("{PUMP}:pump--public"),
        format!("{POKER}:poker--public"),
    );
    let (got, problems) = used_once_noting(
        tmp.path(),
        &poker,
        &[&vault, &pump, &glue, &glue_too],
        &parts,
        &[&poker_public, &pump_public],
    );
    assert_eq!(
        got[0],
        [2],
        "the vault and the pump found by the trait: {problems:#?}"
    );
    assert!(
        got[1] == [7] || got[1] == [101],
        "one glue's offer ran on the pump, not both: {:?} {problems:#?}",
        got[1]
    );
    assert!(
        problems.iter().any(|p| p.contains("offered by both")
            && p.contains(&format!("`{GLUE}`"))
            && p.contains(&format!("`{GLUE_TOO}`"))),
        "the clash refused at load, both mods named: {problems:#?}"
    );
}

/// `with` a trait (X3; trait-remainders): a handler's parameter `user: Entity with
/// Watched` runs only where the user offers the trait, and `user.Watched` is the
/// thing that offers it; `if let e: Entity with Watched = entity` asks the same of
/// the rig. The player's body and the rig each carry the vault, which offers
/// `Watched` in another mod.
#[test]
fn a_with_names_a_trait_where_a_component_would_go() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(&vault, VAULT, "", VAULT_SCRIPT);
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Poker {
    sync var asked = 0
    sync var mine = 0

    on use(user: Entity with Watched) {
        asked += 1
        user.Watched.poke()
        if let e: Entity with Watched = entity {
            mine += 1
            e.Watched.poke()
        }
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds");
    let (vault_part, vault_public) = (format!("{VAULT}:vault"), format!("{VAULT}:vault--public"));
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[&vault_part, &vault_public], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{POKER}:poker\": (),
        \"{POKER}:poker--public\": (),
        \"{vault_part}\": (),
        \"{vault_public}\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&poker)
        .with_dev_mod(&vault)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let poker_vars = ints(&support::part(
        &mut server,
        rig,
        &format!("{POKER}:poker--public"),
    ));
    let problems = support::notices(&mut server);
    assert_eq!(
        poker_vars,
        [1, 1],
        "the handler ran for a user that offers it, and the rig offers it too: {problems:#?}"
    );
    assert_eq!(
        ints(&support::part(&mut server, body, &vault_public)),
        [1],
        "the user's vault poked through `user.Watched`"
    );
    assert_eq!(
        ints(&support::part(&mut server, rig, &vault_public)),
        [1],
        "the rig's vault poked through `e.Watched`"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

/// A trait in a loop's filter [M8, X3; the owner's decision 3, 2026-12-04]: `for w:
/// Watched in [user, entity]` runs for the items that offer it, `w` the thing on each;
/// `for e: Entity with Watched in …` likewise with `e.Watched`; `if let w: Watched =
/// user` binds the thing when the user offers it. Ada's body and the rig carry the
/// vault; the lump carries nothing, so its use runs the loops for the rig alone.
#[test]
fn a_loops_filter_runs_for_the_items_that_offer_its_trait() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(&vault, VAULT, "", VAULT_SCRIPT);
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!(
            "{VAULT} = \"^0.1\"
"
        ),
        "component Poker {
    sync var looped = 0
    sync var filtered = 0
    sync var asked = 0

    on use(user: Entity) {
        for w: Watched in [user, entity] {
            looped += 1
            w.poke()
        }
        for e: Entity with Watched in [user] {
            filtered += 1
            e.Watched.poke()
        }
        if let w: Watched = user {
            asked += 1
        }
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds");
    let (vault_part, vault_public) = (format!("{VAULT}:vault"), format!("{VAULT}:vault--public"));
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[&vault_part, &vault_public], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{POKER}:poker\": (),
        \"{POKER}:poker--public\": (),
        \"{vault_part}\": (),
        \"{vault_public}\": (),
    }})
"
        ),
    );
    write(
        &players,
        "data/archetypes/lump.ron",
        &format!(
            "Archetype(id: \"{PACK}:lump\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&poker)
        .with_dev_mod(&vault)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    let lump = support::spawn(&mut server, &format!("{PACK}:lump"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    support::use_entity(&mut server, lump, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let problems = support::notices(&mut server);
    assert_eq!(
        ints(&support::part(
            &mut server,
            rig,
            &format!("{POKER}:poker--public"),
        )),
        [3, 1, 1],
        "ada's use looped over both and asked her; the lump's looped over the rig alone: {problems:#?}"
    );
    assert_eq!(
        ints(&support::part(&mut server, body, &vault_public)),
        [2],
        "ada's vault poked by each loop"
    );
    assert_eq!(
        ints(&support::part(&mut server, rig, &vault_public)),
        [2],
        "the rig's vault poked once by each use's first loop"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

#[test]
fn a_trait_function_that_fails_crosses_its_failure() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(
        &vault,
        VAULT,
        "",
        "pub enum Short { few(left: int) }

pub trait Stocked {
    fn draw(n: int) -> int fails Short acts
}

pub component Vault: Stocked {
    sync var stock = 3
    sync var draws = 0

    fn draw(n: int) -> int fails Short acts {
        draws += 1
        if n > stock {
            fail .few(stock)
        }
        stock -= n
        return n
    }
}
",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Poker {
    sync var got = 0
    sync var left = 0

    on use(user: Entity) {
        for s in world.all(Stocked) {
            got += s.draw(2) ?? -1
            match s.draw(5) {
                n: int => { got += n }
                .few(n) => { left = n }
                else => {}
            }
        }
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds against the vault");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{POKER}:poker\": (),
        \"{POKER}:poker--public\": (),
        \"{VAULT}:vault\": (),
        \"{VAULT}:vault--public\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&poker)
        .with_dev_mod(&vault)
        .with_dev_mod(&players)
        .boot()
        .expect("the two mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    // The first draw went through (3 - 2 = 1 left); the second failed, its
    // `draws += 1` undone with it, and the poker read what was left.
    let vault_vars = ints(&support::part(
        &mut server,
        rig,
        &format!("{VAULT}:vault--public"),
    ));
    let poker_vars = ints(&support::part(
        &mut server,
        rig,
        &format!("{POKER}:poker--public"),
    ));
    let problems = support::notices(&mut server);
    let seen = format!("vault {vault_vars:?}, poker {poker_vars:?}, problems {problems:#?}");
    assert_eq!(
        vault_vars,
        [1, 1],
        "stock and draws: only the failed call undone; {seen}"
    );
    assert_eq!(
        poker_vars,
        [2, 1],
        "got the first draw, and the failure's `left`; {seen}"
    );
    assert!(problems.is_empty(), "no problem: {seen}");
    server.shutdown().unwrap();
}

const KILN: &str = "patina-e2e-kiln";

/// crossmod-1 W: a dependency's `pub fn` that waits, and the caller waiting with it
/// as one task: the callee's body runs in a task of its own mod, and the caller
/// resumes with what it gave back.
#[test]
fn a_call_between_mods_waits_with_the_callee() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let kiln = tmp.path().join(KILN);
    a_mod(
        &kiln,
        KILN,
        "",
        "pub component Kiln {
    sync var heat = 0
    sync var fired = 0

    pub fn fire(to: int) -> int {
        fired += 1
        wait 1s
        heat = to
        return heat * 2
    }
}
",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{KILN} = \"^0.1\"\n"),
        "component Poker {
    needs kiln: Kiln
    sync var got = 0
    sync var after = 0

    on use(user: Entity) {
        got = kiln.fire(5)
        after += 1
    }
}
",
    );
    Session::open(&kiln, &[]).build().expect("the kiln builds");
    Session::open(&poker, std::slice::from_ref(&kiln))
        .build()
        .expect("the poker builds against it");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{POKER}:poker\": (),
        \"{POKER}:poker--public\": (),
        \"{KILN}:kiln\": (),
        \"{KILN}:kiln--public\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&poker)
        .with_dev_mod(&kiln)
        .with_dev_mod(&players)
        .boot()
        .expect("the two mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let parts = |server: &mut _| {
        (
            ints(&support::part(
                server,
                rig,
                &format!("{POKER}:poker--public"),
            )),
            ints(&support::part(server, rig, &format!("{KILN}:kiln--public"))),
        )
    };
    support::use_entity(&mut server, body, rig);
    // A few ticks in: the kiln's task has begun and waits; the poker waits on it.
    server.step_with(&mut [&mut ada], 6).unwrap();
    let (poker_vars, kiln_vars) = parts(&mut server);
    let problems = support::notices(&mut server);
    assert_eq!(
        (poker_vars.clone(), kiln_vars.clone()),
        (vec![0, 0], vec![0, 1]),
        "while the kiln waits: {problems:#?}"
    );
    // Past its second (40 ticks a second): the kiln went on, and the poker resumed
    // with what it gave back.
    server.step_with(&mut [&mut ada], 70).unwrap();
    let (poker_vars, kiln_vars) = parts(&mut server);
    let problems = support::notices(&mut server);
    let seen = format!("poker {poker_vars:?}, kiln {kiln_vars:?}, problems {problems:#?}");
    assert_eq!(kiln_vars, [5, 1], "the kiln after its wait; {seen}");
    assert_eq!(
        poker_vars,
        [10, 1],
        "the poker resumed with the result; {seen}"
    );
    assert!(problems.is_empty(), "no problem: {seen}");
    server.shutdown().unwrap();
}

/// lists-seams S4, S5: a dependency's `pub fn` that waits, started (the caller goes on
/// at once and keeps the `Task`), started and cancelled at once (the call ends with
/// it: its later code never runs), and raced in `wait first` against a time it beats.
#[test]
fn a_call_between_mods_that_waits_is_started_cancelled_and_raced() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let kiln = tmp.path().join(KILN);
    a_mod(
        &kiln,
        KILN,
        "",
        "pub component Kiln {
    sync var heat = 0
    sync var fired = 0

    pub fn fire(to: int) -> int {
        fired += 1
        wait 1s
        heat += to
        return to * 2
    }
}
",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{KILN} = \"^0.1\"\n"),
        "component Poker {
    needs kiln: Kiln
    sync var raced = 0
    sync var went_on = 0
    sync var uses = 0
    var firing: Task? = none

    on use(user: Entity) {
        uses += 1
        if uses == 1 {
            firing = start kiln.fire(5)
            went_on = 1
        } else if uses == 2 {
            let t = start kiln.fire(100)
            t.cancel()
        } else {
            wait first {
                kiln.fire(7) => { raced = 1 }
                3s => { raced = 2 }
            }
        }
    }
}
",
    );
    Session::open(&kiln, &[]).build().expect("the kiln builds");
    Session::open(&poker, std::slice::from_ref(&kiln))
        .build()
        .expect("the poker builds against it");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{POKER}:poker\": (),
        \"{POKER}:poker--public\": (),
        \"{KILN}:kiln\": (),
        \"{KILN}:kiln--public\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&poker)
        .with_dev_mod(&kiln)
        .with_dev_mod(&players)
        .boot()
        .expect("the two mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let parts = |server: &mut _| {
        (
            ints(&support::part(
                server,
                rig,
                &format!("{POKER}:poker--public"),
            )),
            ints(&support::part(server, rig, &format!("{KILN}:kiln--public"))),
        )
    };
    let seen = |server: &mut _| {
        let (p, k) = parts(server);
        let problems = support::notices(server);
        format!("poker {p:?}, kiln {k:?}, problems {problems:#?}")
    };

    // Started: the poker went on at once, the kiln waits.
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 6).unwrap();
    let s = seen(&mut server);
    assert_eq!(parts(&mut server), (vec![0, 1, 1], vec![0, 1]), "{s}");
    // Past its second: the started call ran to its end.
    server.step_with(&mut [&mut ada], 60).unwrap();
    let s = seen(&mut server);
    assert_eq!(parts(&mut server).1, [5, 1], "the started call ended; {s}");

    // Started and cancelled at once: its later code never runs.
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 80).unwrap();
    let s = seen(&mut server);
    let (poker_vars, kiln_vars) = parts(&mut server);
    assert_eq!(poker_vars, [0, 1, 2], "{s}");
    assert_eq!(kiln_vars[0], 5, "the cancelled call added no heat; {s}");

    // Raced against three seconds: the kiln's second wins.
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 80).unwrap();
    let s = seen(&mut server);
    let (poker_vars, kiln_vars) = parts(&mut server);
    assert_eq!(poker_vars, [1, 1, 3], "the call's arm won; {s}");
    assert_eq!(kiln_vars[0], 12, "the raced call added its heat; {s}");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}

const CHORES: &str = "patina-e2e-chores";
const HOUSE: &str = "patina-e2e-house";

/// Q2's "a trait-typed field takes any pub struct offering it from the mod and its
/// dependencies", both ways across one dependency (trait-remainders, base-lib-4 E19).
/// The library (`patina-e2e-chores`) declares a kind of data whose field is its own
/// trait; the game (`patina-e2e-house`) depends on it and declares a kind of its own
/// with a field of the library's trait. Each mod's files hold the other's struct:
/// the game's `Mop` in the library's kind, which the library's code calls through
/// the host (K5's other half), and the library's `Sweep` in the game's kind, which
/// the game's code calls the same way. Each struct answers in its own mod.
#[test]
fn a_trait_field_takes_structs_from_either_side_of_a_dependency() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let chores = tmp.path().join(CHORES);
    a_mod(
        &chores,
        CHORES,
        "",
        "pub data Board in \"boards/\"

pub struct Board {
    id: string
    chore: Chore
}

pub trait Chore {
    fn effort() -> int
}

pub struct Sweep: Chore {
    rooms: int = 1

    fn effort() -> int => rooms * 10
}

pub component Foreman {
    sync var total = 0

    on use(user: Entity) {
        for b in data.all(Board) {
            total += b.chore.effort()
        }
    }
}
",
    );
    write(
        &chores,
        "data/boards/hall.ron",
        &format!("Board(id: \"{CHORES}:hall\", chore: Sweep(rooms: 3))\n"),
    );
    let house = tmp.path().join(HOUSE);
    a_mod(
        &house,
        HOUSE,
        &format!("{CHORES} = \"^0.1\"\n"),
        "pub data Diary in \"diary/\"

pub struct Diary {
    id: string
    chore: Chore
}

pub struct Mop: Chore {
    floors: int = 1

    fn effort() -> int => floors * 100
}

component Keeper {
    sync var total = 0

    on use(user: Entity) {
        for d in data.all(Diary) {
            total += d.chore.effort()
        }
    }
}
",
    );
    write(
        &house,
        "data/boards/kitchen.ron",
        &format!("Board(id: \"{HOUSE}:kitchen\", chore: Mop(floors: 2))\n"),
    );
    write(
        &house,
        "data/diary/monday.ron",
        &format!("Diary(id: \"{HOUSE}:monday\", chore: Sweep(rooms: 4))\n"),
    );
    write(
        &house,
        "data/diary/tuesday.ron",
        &format!("Diary(id: \"{HOUSE}:tuesday\", chore: Mop(floors: 1))\n"),
    );
    Session::open(&chores, &[])
        .build()
        .expect("the library builds");
    Session::open(&house, std::slice::from_ref(&chores))
        .build()
        .expect("the game builds, its files checked against both kinds");
    let (foreman, keeper) = (format!("{CHORES}:foreman"), format!("{HOUSE}:keeper"));
    let (foreman_public, keeper_public) =
        (format!("{foreman}--public"), format!("{keeper}--public"));
    let out = used_once(
        tmp.path(),
        &house,
        &[&chores],
        &[&foreman, &foreman_public, &keeper, &keeper_public],
        &[&foreman_public, &keeper_public],
    );
    assert_eq!(
        out[0],
        [230],
        "the library's board: its own `Sweep` (3 rooms, 30) and the game's `Mop` (2 floors, 200), called through the host"
    );
    assert_eq!(
        out[1],
        [140],
        "the game's diary: the library's `Sweep` (4 rooms, 40), called through the host, and its own `Mop` (1 floor, 100)"
    );
}

// ---- What waits on the engine (specs/crossmod-1-engine-asks.md) ------------------------

/// Boot `main` with `others` and the player pack, spawn a rig of `components`, use
/// it once and give each part in `read`'s ints. Nothing may go wrong.
fn used_once(
    tmp: &std::path::Path,
    main: &std::path::Path,
    others: &[&std::path::Path],
    components: &[&str],
    read: &[&str],
) -> Vec<Vec<i64>> {
    let (out, problems) = used_once_noting(tmp, main, others, components, read);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    out
}

/// [`used_once`], giving what went wrong too.
fn used_once_noting(
    tmp: &std::path::Path,
    main: &std::path::Path,
    others: &[&std::path::Path],
    components: &[&str],
    read: &[&str],
) -> (Vec<Vec<i64>>, Vec<String>) {
    let players = tmp.join(PACK);
    player_pack(&players, PACK, &[], false);
    let mut parts = String::from("        \"manifold-sim:position\": (),\n");
    for c in components {
        parts.push_str(&format!("        \"{c}\": (),\n"));
    }
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,\n    components: {{\n{parts}    }})\n"
        ),
    );
    let mut test = ModTest::at(main);
    for o in others {
        test = test.with_dev_mod(o);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let out = read
        .iter()
        .map(|p| ints(&support::part(&mut server, rig, p)))
        .collect();
    let problems = support::notices(&mut server);
    server.shutdown().unwrap();
    (out, problems)
}

#[test]
fn an_if_mod_block_runs_only_when_the_mod_is_there() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let pump = tmp.path().join(PUMP);
    a_mod(
        &pump,
        PUMP,
        "",
        "pub component Pump {\n    sync var rate = 1\n}\n",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{PUMP} = {{ version = \"^0.1\", optional = true }}\n"),
        "component Poker {
    sync var uses = 0

    on use(user: Entity) {
        if mod patina_e2e_pump {
            uses += 1
        } else {
            uses = -1
        }
    }
}
",
    );
    Session::open(&pump, &[]).build().expect("the pump builds");
    Session::open(&poker, std::slice::from_ref(&pump))
        .build()
        .expect("the poker builds against it");
    let part = format!("{POKER}:poker--public");
    let poker_parts = [format!("{POKER}:poker"), part.clone()];
    let parts: Vec<&str> = poker_parts.iter().map(String::as_str).collect();
    let without = used_once(tmp.path(), &poker, &[], &parts, &[&part]);
    assert_eq!(without, [vec![-1]], "the block skipped without the pump");
    let with = used_once(tmp.path(), &poker, &[&pump], &parts, &[&part]);
    assert_eq!(with, [vec![1]], "the block run with it");
}

/// X5: an optional dependency installed at a version its range doesn't take is
/// reported and skipped, not a refused load. The poker takes the pump at `^0.1` and
/// is built against 0.1.0; with the pump's 0.2.0 installed, the mods boot, the
/// poker's `if mod` block is skipped as when the pump is missing, and the pump's mod
/// loads on its own.
#[test]
fn x5_an_optional_dependency_installed_outside_its_range_is_skipped() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let pump = tmp.path().join(PUMP);
    a_mod(
        &pump,
        PUMP,
        "",
        "pub component Pump {\n    sync var rate = 1\n}\n",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{PUMP} = {{ version = \"^0.1\", optional = true }}\n"),
        "component Poker {
    sync var uses = 0

    on use(user: Entity) {
        if mod patina_e2e_pump {
            uses += 1
        } else {
            uses = -1
        }
    }
}
",
    );
    Session::open(&pump, &[]).build().expect("the pump builds");
    Session::open(&poker, std::slice::from_ref(&pump))
        .build()
        .expect("the poker builds against it");
    let part = format!("{POKER}:poker--public");
    let poker_parts = [format!("{POKER}:poker"), part.clone()];
    let parts: Vec<&str> = poker_parts.iter().map(String::as_str).collect();
    let within = used_once(tmp.path(), &poker, &[&pump], &parts, &[&part]);
    assert_eq!(within, [vec![1]], "the block runs with the pump at 0.1.0");

    // The pump's next major version, which the poker's range doesn't take.
    let toml = std::fs::read_to_string(pump.join("mod.toml")).unwrap();
    write(
        &pump,
        "mod.toml",
        &toml.replace("version = \"0.1.0\"", "version = \"0.2.0\""),
    );
    Session::open(&pump, &[]).build().expect("the pump 0.2.0 builds");
    let outside = used_once(tmp.path(), &poker, &[&pump], &parts, &[&part]);
    assert_eq!(
        outside,
        [vec![-1]],
        "the block is skipped with the pump at 0.2.0, as without it"
    );
}

const SHOP: &str = "patina-e2e-shop";

/// X4 (b) [the owner's decision, 2026-12-04]: a trait's call carries a list, a map and
/// a thing between two mods, and its event carries them back. The shop's mod declares
/// `Stocked` and offers it; the clerk's mod, depending on it, stocks whatever offers
/// it (a list of items, a map of prices, and the thing itself as where they came
/// from), reads its shelf back as a list, and hears `restocked` with the same values
/// from whatever offers the trait (a trait's event carries its values, 2026-12-04).
#[test]
fn a_trait_call_and_its_event_carry_lists_maps_and_things() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let shop = tmp.path().join(SHOP);
    a_mod(
        &shop,
        SHOP,
        "",
        "pub trait Stocked {
    fn stock(items: [int], prices: [int: int], from: Stocked?) acts
    fn shelf() -> [int]
    event restocked(items: [int], prices: [int: int], from: Stocked?)
}

pub component Shop: Stocked {
    sync var total = 0
    sync var priced = 0
    sync var handed = 0

    fn stock(items: [int], prices: [int: int], from: Stocked?) acts {
        for i in items {
            total += i
        }
        for _, p in prices {
            priced += p
        }
        if let f = from {
            handed += 1
        }
        emit restocked(items, prices: prices, from: from)
    }

    fn shelf() -> [int] {
        return [total, priced]
    }
}
",
    );
    let clerk = tmp.path().join(POKER);
    a_mod(
        &clerk,
        POKER,
        &format!(
            "{SHOP} = \"^0.1\"
"
        ),
        "component Clerk {
    sync var reached = 0
    sync var shelved = 0
    sync var heard = 0
    sync var heard_values = 0

    on use(user: Entity) {
        for s in world.all(Stocked) {
            s.stock([1, 2, 3], prices: [1: 10, 2: 20], from: s)
            let shelf = s.shelf()
            shelved = (shelf[0] ?? 0) * 1000 + (shelf[1] ?? 0)
            reached += 1
        }
    }

    on Stocked.restocked(thing: Stocked, items: [int], prices: [int: int], from: Stocked?) {
        heard += 1
        heard_values = items.count * 100 + prices.count * 10
        if let f = from {
            heard_values += 1000
        }
    }
}
",
    );
    Session::open(&shop, &[]).build().expect("the shop builds");
    Session::open(&clerk, std::slice::from_ref(&shop))
        .build()
        .expect("the clerk builds against it");
    let clerk_part = format!("{POKER}:clerk--public");
    let shop_part = format!("{SHOP}:shop--public");
    let names = [
        format!("{POKER}:clerk"),
        clerk_part.clone(),
        format!("{SHOP}:shop"),
        shop_part.clone(),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let got = used_once(
        tmp.path(),
        &clerk,
        &[&shop],
        &parts,
        &[&clerk_part, &shop_part],
    );
    assert_eq!(
        got,
        [vec![1, 6030, 1, 1320], vec![6, 30, 1]],
        "the call carried the list, the map and the thing, the shelf came back as a          list, and the event carried them back"
    );
}

#[test]
fn a_trait_event_is_heard_from_a_mod_not_depended_on() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(&vault, VAULT, "", VAULT_SCRIPT);
    // The pump's mod offers the vault's trait, and raises its event.
    let pump = tmp.path().join(PUMP);
    a_mod(
        &pump,
        PUMP,
        &format!("{VAULT} = \"^0.1\"\n"),
        "pub component Pump: Watched {
    sync var pokes = 0

    fn poke() acts {
        pokes += 1
        emit changed
    }
}
",
    );
    // The poker depends on the trait's mod only, and hears the trait's event from
    // whatever offers it.
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Poker {
    sync var heard = 0

    on use(user: Entity) {
        for w in world.all(Watched) {
            w.poke()
        }
    }

    on Watched.changed(thing: Watched) {
        heard += 1
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&pump, std::slice::from_ref(&vault))
        .build()
        .expect("the pump builds");
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds");
    let part = format!("{POKER}:poker--public");
    let names = [
        format!("{POKER}:poker"),
        part.clone(),
        format!("{PUMP}:pump"),
        format!("{PUMP}:pump--public"),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let got = used_once(tmp.path(), &poker, &[&vault, &pump], &parts, &[&part]);
    assert_eq!(
        got,
        [vec![1]],
        "the pump's raise heard by a mod not depending on it"
    );
}

#[test]
fn a_contract_mod_publishes_and_a_dependent_loads() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    // The contract: a trait and nothing that runs.
    let vocab = tmp.path().join("patina-e2e-vocab");
    a_mod(
        &vocab,
        "patina-e2e-vocab",
        "",
        "pub trait Pokeable {\n    fn poke() acts\n}\n",
    );
    // A contract's manifest: no component, no runtime (the engine refuses either).
    write(
        &vocab,
        "mod.toml",
        "[package]
id = \"patina-e2e-vocab\"
name = \"patina-e2e-vocab\"
display_name = \"patina-e2e-vocab\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"contract\"
data_format = 1
",
    );
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        "patina-e2e-vocab = \"^0.1\"\n",
        "component Poker: Pokeable {
    sync var pokes = 0

    fn poke() acts {
        pokes += 1
    }

    on use(user: Entity) {
        for p in world.all(Pokeable) {
            p.poke()
        }
    }
}
",
    );
    Session::open(&vocab, &[])
        .build()
        .expect("the contract builds");
    Session::open(&poker, std::slice::from_ref(&vocab))
        .build()
        .expect("the poker builds against it");
    let part = format!("{POKER}:poker--public");
    let names = [format!("{POKER}:poker"), part.clone()];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let got = used_once(tmp.path(), &poker, &[&vocab], &parts, &[&part]);
    assert_eq!(
        got,
        [vec![1]],
        "a dependent of the contract loads and offers it"
    );
}

#[test]
fn a_trait_is_asked_of_one_entity() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    a_mod(&vault, VAULT, "", VAULT_SCRIPT);
    let poker = tmp.path().join(POKER);
    a_mod(
        &poker,
        POKER,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Poker {
    sync var asked = 0

    on use(user: Entity) {
        if let w = entity.Watched? {
            asked += 1
            w.poke()
        }
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&poker, std::slice::from_ref(&vault))
        .build()
        .expect("the poker builds");
    let (p, v) = (
        format!("{POKER}:poker--public"),
        format!("{VAULT}:vault--public"),
    );
    let names = [
        format!("{POKER}:poker"),
        p.clone(),
        format!("{VAULT}:vault"),
        v.clone(),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let got = used_once(tmp.path(), &poker, &[&vault], &parts, &[&p, &v]);
    assert_eq!(
        got,
        [vec![1], vec![1]],
        "the rig's vault asked for and poked"
    );
}

/// `internal fn` (the owner, 2026-11-21; `specs/internal-fn.md`): its own mod's
/// components call it, and the engine refuses any other mod's call. The clerk is built
/// while the vault's `tell` is `pub`; then the vault makes it `internal`. The clerk's
/// build against the new surface is refused (P0230) and leaves its component alone; the
/// component it has still calls `tell`, and the engine refuses that call, while the
/// vault's own teller calls it on the same use. On an engine without `internal_fns` an
/// `internal fn` isn't declared at all, so there is no call to refuse: the test stops
/// after the refused build.
#[test]
fn an_internal_fn_is_its_own_mods_and_the_engine_refuses_another() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join(VAULT);
    let told = |tell: &str| {
        format!(
            "pub component Vault {{
    sync var told = 0

    {tell} tell(n: int) {{
        told += n
    }}
}}

component Teller {{
    needs vault: Vault
    var uses = 0

    on use(user: Entity) {{
        uses += 1
        vault.tell(5)
    }}
}}
"
        )
    };
    a_mod(&vault, VAULT, "", &told("pub fn"));
    let clerk = tmp.path().join(CLERK);
    a_mod(
        &clerk,
        CLERK,
        &format!("{VAULT} = \"^0.1\"\n"),
        "component Clerk {
    needs vault: Vault
    var uses = 0

    on use(user: Entity) {
        uses += 1
        vault.tell(1)
    }
}
",
    );
    Session::open(&vault, &[])
        .build()
        .expect("the vault builds");
    Session::open(&clerk, std::slice::from_ref(&vault))
        .build()
        .expect("the clerk builds while `tell` is `pub`");

    // The vault makes `tell` its own: off its surface, so the clerk can't name it.
    let mut provider = Session::open(&vault, &[]);
    provider
        .save("main.pta", &told("internal fn"))
        .expect("the vault builds with `tell` internal");
    let refused = Session::open(&clerk, std::slice::from_ref(&vault))
        .build()
        .expect_err("the clerk can't name it now");
    assert!(refused.iter().any(|e| e.contains("P0230")), "{refused:#?}");
    if !provider.driver.db.backend.reads_callers() {
        return;
    }

    let names = [
        format!("{CLERK}:clerk"),
        format!("{VAULT}:vault"),
        format!("{VAULT}:vault--public"),
        format!("{VAULT}:teller"),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let public = format!("{VAULT}:vault--public");
    let (got, problems) = used_once_noting(tmp.path(), &clerk, &[&vault], &parts, &[&public]);
    assert_eq!(
        got,
        [vec![5]],
        "the teller's call landed, the clerk's didn't: {problems:#?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains(&format!("is internal to `{VAULT}`"))),
        "the engine refused the clerk's call: {problems:#?}"
    );
}

const SHELF: &str = "patina-e2e-shelf";
const ASKER: &str = "patina-e2e-asker";
const AISLE: &str = "patina-e2e-aisle";

/// The X4 batch: a list and a map that may be missing, a text inside a struct and a
/// list, and a dependency's `extend` of its own struct, across a call between mods.
/// Written on 2026-12-01 and not run that night (the night's rule); it runs in the
/// final verification.
#[test]
fn compound_values_and_a_structs_extend_cross_a_call() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let shelf = tmp.path().join(SHELF);
    a_mod(
        &shelf,
        SHELF,
        "",
        "pub struct Span {
    low: int
    high: int
}

extend Span {
    pub fn width(by: int) -> int {
        return (self.high - self.low) * by
    }
}

pub struct Notice {
    title: text
    count: int
}

pub component Shelf {
    sync var total = 0

    pub fn take(of: [int]?) -> int {
        if let all = of {
            total += all.count
            return all.count
        }
        return 100
    }

    pub fn stock() -> [int]? {
        return [1, 2, 3]
    }

    pub fn tally(of: [string: int]?) -> int {
        if let m = of {
            return m.count
        }
        return 0
    }

    pub fn post(n: Notice) {
        total += n.count
    }

    pub fn titles() -> [text] {
        return [\"Hear ye!\", \"Oyez!\"]
    }
}
",
    );
    let asker = tmp.path().join(ASKER);
    a_mod(
        &asker,
        ASKER,
        &format!("{SHELF} = \"^0.1\"\n"),
        "component Asker {
    needs shelf: Shelf
    sync var got = 0
    sync var none_back = 0
    sync var listed = 0
    sync var wide = 0
    sync var titles = 0

    on use(user: Entity) {
        got = shelf.take([4, 5])
        none_back = shelf.take(none)
        if let st = shelf.stock() {
            listed = st.count
        }
        var m: [string: int] = [:]
        m[\"a\"] = 1
        listed += 10 * shelf.tally(m)
        shelf.post(Notice(title: \"Hear ye!\", count: 7))
        wide = Span(low: 2, high: 7).width(by: 3)
        titles = shelf.titles().count
    }
}
",
    );
    Session::open(&shelf, &[])
        .build()
        .expect("the shelf builds");
    Session::open(&asker, std::slice::from_ref(&shelf))
        .build()
        .expect("the asker builds against it");

    let aisle = tmp.path().join(AISLE);
    player_pack(&aisle, AISLE, &[], false);
    write(
        &aisle,
        "data/archetypes/stall.ron",
        &format!(
            "Archetype(id: \"{AISLE}:stall\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{ASKER}:asker\": (),
        \"{ASKER}:asker--public\": (),
        \"{SHELF}:shelf\": (),
        \"{SHELF}:shelf--public\": (),
    }})
"
        ),
    );

    let booted = ModTest::at(&asker)
        .with_dev_mod(&shelf)
        .with_dev_mod(&aisle)
        .boot()
        .expect("the two mods boot");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let stall = support::spawn(&mut server, &format!("{AISLE}:stall"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, stall);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let shelf_vars = ints(&support::part(
        &mut server,
        stall,
        &format!("{SHELF}:shelf--public"),
    ));
    assert_eq!(shelf_vars, [9], "two items taken, and the notice's seven");
    let asker_vars = ints(&support::part(
        &mut server,
        stall,
        &format!("{ASKER}:asker--public"),
    ));
    assert_eq!(
        asker_vars,
        [2, 100, 13, 15, 2],
        "the list in an optional, none, the stock's three and the map's one, the span's \
         width from the shelf's mod, and the two titles"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
/// A mod with a `pub block Rail` (its definition under `assets/`) and no code on it:
/// the type a glue offers a trait for.
const RAILS: &str = "patina-e2e-rails";
/// The trait's mod: `pub trait Shiny`, and a finder that searches by it.
const FINDER: &str = "patina-e2e-finder";

fn rails(dir: &std::path::Path) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{RAILS}\"
name = \"{RAILS}\"
display_name = \"{RAILS}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{}.component.wasm\"
data_format = 1

[assets]
dir = \"assets\"

[runtime]
memory = \"scratch\"
",
            RAILS.replace('-', "_")
        ),
    );
    write(
        dir,
        "assets/blocks/rail.ron",
        &format!(
            "Block(
    name: \"{RAILS}:rail\",
    is_solid: true,
    render_pass: Opaque,
    textures: All(\"{RAILS}:block/rail\"),
    properties: [(name: \"worn\", kind: Bool, default: false)],
)
"
        ),
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        "[\n    \"blocks/rail.ron\",\n]\n",
    );
    write(dir, "scripts/main.pta", "pub block Rail {\n}\n");
}

/// A glue mod `id` offering `Shiny` for the rails' block type, its `shine` the
/// block's centre's height doubled, plus `plus`.
fn rail_glue(dir: &std::path::Path, id: &str, plus: i64) {
    a_mod(
        dir,
        id,
        &format!("{RAILS} = \"^0.1\"\n{FINDER} = \"^0.1\"\n"),
        &format!(
            "extend patina_e2e_rails.Rail: Shiny {{
    fn shine() -> int {{
        if let rail = self.Rail {{
            return round(rail.position.y / 1m * 2) + {plus}
        }}
        return -1
    }}
}}
"
        ),
    );
}

/// The finder used once, with a rail two cells from it, and each glue in `glues`
/// loaded after the rails and the finder: what the finder found and summed, and the
/// problems told.
fn rails_shone(tmp: &std::path::Path, glues: &[&std::path::Path]) -> (Vec<i64>, i64, Vec<String>) {
    let rails_dir = tmp.join(RAILS);
    rails(&rails_dir);
    let finder = tmp.join(FINDER);
    a_mod(
        &finder,
        FINDER,
        "",
        "pub trait Shiny {
    fn shine() -> int
}

component Finder {
    sync var found = 0
    sync var total = 0

    on use(user: Entity) {
        for s in world.all(Shiny, within: 8m, of: entity.position) {
            found += 1
            total += s.shine()
        }
    }
}
",
    );
    Session::open(&rails_dir, &[])
        .build()
        .expect("the rails build");
    Session::open(&finder, &[])
        .build()
        .expect("the finder builds");
    for g in glues {
        Session::open(g, &[rails_dir.clone(), finder.clone()])
            .build()
            .expect("the glue builds against both");
    }
    let players = tmp.join(PACK);
    player_pack(&players, PACK, &[], true);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{FINDER}:finder\": (),
        \"{FINDER}:finder--public\": (),
    }})
"
        ),
    );
    let mut test = ModTest::at(&finder).with_dev_mod(&rails_dir);
    for g in glues {
        test = test.with_dev_mod(g);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    // The chunks around the body load before a block is set in them.
    server.step_with(&mut [&mut ada], 60).unwrap();
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let near = [
        at.x.floor() as i32 + 2,
        at.y.floor() as i32,
        at.z.floor() as i32,
    ];
    let rail = format!("{RAILS}:rail");
    server.set_block(near, &rail).unwrap();
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    assert_eq!(
        server.block_at(near).unwrap().as_deref(),
        Some(rail.as_str())
    );
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let got = ints(&support::part(
        &mut server,
        rig,
        &format!("{FINDER}:finder--public"),
    ));
    let problems = support::notices(&mut server);
    server.shutdown().unwrap();
    (got, i64::from(near[1]) * 2 + 1, problems)
}

/// A glue mod offers a trait for another mod's block type (X3; the owner's decision,
/// 2026-12-05): a search by the trait finds the rail, which offers nothing itself,
/// and the call runs the glue's function on it, `self` the rail where it is.
#[test]
fn a_glue_mod_offers_a_trait_for_another_mods_block_type() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let glue = tmp.path().join(GLUE);
    rail_glue(&glue, GLUE, 1000);
    let (got, centre, problems) = rails_shone(tmp.path(), &[&glue]);
    assert_eq!(
        got,
        [1, centre + 1000],
        "the rail found by the trait and shone by the glue: {problems:#?}"
    );
    assert!(problems.is_empty(), "no problem: {problems:#?}");
}

/// Two glue mods offering one trait for one block type (X3: "each type offers a
/// trait once per server; clashes are refused at load", the engine's E5): the mod
/// later in load order is refused, named with the other, and the first offer keeps
/// working.
#[test]
fn a_second_glue_mods_clashing_offer_for_a_block_type_is_refused_at_load() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let glue = tmp.path().join(GLUE);
    rail_glue(&glue, GLUE, 1000);
    const GLUE_TOO: &str = "patina-e2e-glue-too";
    let glue_too = tmp.path().join(GLUE_TOO);
    rail_glue(&glue_too, GLUE_TOO, 2000);
    let (got, centre, problems) = rails_shone(tmp.path(), &[&glue, &glue_too]);
    assert_eq!(got[0], 1, "the rail found once: {problems:#?}");
    assert!(
        got[1] == centre + 1000 || got[1] == centre + 2000,
        "one glue's offer ran on the rail, not both: {got:?} {problems:#?}"
    );
    assert!(
        problems.iter().any(|p| p.contains("offered by both")
            && p.contains(&format!("`{GLUE}`"))
            && p.contains(&format!("`{GLUE_TOO}`"))),
        "the clash refused at load, both mods named: {problems:#?}"
    );
}

/// Inside a glue on another mod's block type there is no entity (A6; the owner's
/// decision, 2026-12-05): a bare `play_cue(…, at: self.position)` reaches the world,
/// heard by the player near the rail, and `self.cell` is the rail's `BlockPos`, the
/// cell `world.is_empty` reads. The trait's function is `acts`, so it may play a
/// sound.
#[test]
fn a_glue_on_a_block_plays_a_cue_at_it_and_knows_its_cell() {
    home();
    const ANSWERS_FINDER: &str = "patina-r7-answers-finder";
    const ANSWERS_GLUE: &str = "patina-r7-answers-glue";
    let tmp = tempfile::tempdir().unwrap();
    let content = support::repo().join("tests/mods/test-patina");
    let rails_dir = tmp.path().join(RAILS);
    rails(&rails_dir);
    let finder = tmp.path().join(ANSWERS_FINDER);
    a_mod(
        &finder,
        ANSWERS_FINDER,
        "",
        "pub trait Flares {
    fn flare() -> int acts
}

component Finder {
    sync var found = 0
    sync var total = 0

    on use(user: Entity) {
        for s in world.all(Flares, within: 8m, of: entity.position) {
            found += 1
            total += s.flare()
        }
    }
}
",
    );
    let glue = tmp.path().join(ANSWERS_GLUE);
    write(
        &glue,
        "mod.toml",
        &format!(
            "[package]
id = \"{ANSWERS_GLUE}\"
name = \"{ANSWERS_GLUE}\"
display_name = \"{ANSWERS_GLUE}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{}.component.wasm\"
data_format = 1

[deps]
{RAILS} = \"^0.1\"
{ANSWERS_FINDER} = \"^0.1\"
test-patina = \"^0.1\"

[permissions]
uses = [\"gameplay.presentation\"]

[runtime]
memory = \"scratch\"
",
            ANSWERS_GLUE.replace('-', "_")
        ),
    );
    write(
        &glue,
        "scripts/main.pta",
        "extend patina_e2e_rails.Rail: Flares {
    fn flare() -> int acts {
        play_cue(@test:door_creak, at: self.position)
        if world.is_empty(self.cell) {
            return -1
        }
        return self.cell.x * 1000 + self.cell.y
    }
}
",
    );
    Session::open(&rails_dir, &[])
        .build()
        .expect("the rails build");
    Session::open(&finder, &[])
        .build()
        .expect("the finder builds");
    Session::open(&glue, &[rails_dir.clone(), finder.clone(), content.clone()])
        .build()
        .expect("the glue builds against all three");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], true);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{ANSWERS_FINDER}:finder\": (),
        \"{ANSWERS_FINDER}:finder--public\": (),
    }})
"
        ),
    );
    let booted = ModTest::at(&finder)
        .with_dev_mod(&content)
        .with_dev_mod(&rails_dir)
        .with_dev_mod(&glue)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let creak = server
        .sound_event_id("test:door_creak")
        .unwrap()
        .expect("the creak is a sound event");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    // The chunks around the body load before a block is set in them.
    server.step_with(&mut [&mut ada], 60).unwrap();
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let near = [
        at.x.floor() as i32 + 2,
        at.y.floor() as i32,
        at.z.floor() as i32,
    ];
    let rail = format!("{RAILS}:rail");
    server.set_block(near, &rail).unwrap();
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    assert_eq!(
        server.block_at(near).unwrap().as_deref(),
        Some(rail.as_str())
    );
    let heard_before = ada
        .sound_events()
        .iter()
        .filter(|s| s.event == creak)
        .count();
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 10).unwrap();
    let got = ints(&support::part(
        &mut server,
        rig,
        &format!("{ANSWERS_FINDER}:finder--public"),
    ));
    let heard = ada
        .sound_events()
        .iter()
        .filter(|s| s.event == creak)
        .count()
        - heard_before;
    let problems = support::notices(&mut server);
    server.shutdown().unwrap();
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    assert_eq!(
        got,
        [1, i64::from(near[0]) * 1000 + i64::from(near[1])],
        "the rail found, and its cell is where it was set"
    );
    assert_eq!(heard, 1, "the glue's cue, played at the rail, reached ada");
}
