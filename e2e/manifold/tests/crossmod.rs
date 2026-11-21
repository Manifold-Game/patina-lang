//! crossmod-1 end to end: calls between mods that carry lists and maps, a call that
//! fails (only it undone, its error the caller's to handle), and a dependency's
//! component's trait event heard through `needs`.
//!
//! Two mods: the provider (`patina-e2e-vault`, a `pub component Vault` offering a
//! trait with an event) and the game's (`patina-e2e-clerk`, which depends on it: a
//! `Clerk` that calls the vault when used and hears its trait's event).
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
    fn poke()
    event changed()
}

pub component Vault: Watched {
    sync var stock = 3
    sync var taken = 0

    fn poke() {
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
    assert_eq!(vault_vars, [1, 1], "stock and taken: only the failed call undone");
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
    fn poke()
    event changed()
}

pub component Vault: Watched {
    sync var pokes = 0

    fn poke() {
        pokes += 1
    }
}
";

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
    sync var rate = 1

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
    fn poke() {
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
    Session::open(&vault, &[]).build().expect("the vault builds");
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
    assert_eq!(pump_vars, [7], "the glue's offer ran on the pump, through its surface");
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
