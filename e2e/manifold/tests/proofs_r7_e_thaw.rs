//! base-logic's `Freezable` (the owner's item 683, base-logic 0.3.0) thawed from a game
//! (decision-proofs, unit r7/proofs-4, fork E): two mods that know nothing of each
//! other, both on base-logic. The icebox offers the trait (an icicle that freezes for
//! the time it is given and melts by itself after it, or at once when thawed; a pebble
//! that counts what is done to it and leaves `is_frozen` to the trait's default); the
//! sun mod freezes and thaws whatever near it says it can freeze, through the trait,
//! as `base_traits.rs` does `Burnable` and `Powered`.
//!
//! - `a_game_thaws_what_any_mod_says_can_freeze`: the frost freezes the icicle and the
//!   pebble; the sun counts what says it is frozen (the icicle by its own word, the
//!   pebble the default: false) and thaws both: the icicle raises `thawed`, heard by
//!   its needer and, in the sun mod, from whatever offers `Freezable` (`on
//!   Freezable.thawed(thing: Freezable)`), the thing then saying it is not frozen;
//!   frozen again, the icicle melts by itself after the frost's time and is heard
//!   again; a sun on nothing frozen raises nothing.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, base_pack_req, base_packs, home, ints, player_pack, repo, write};

const ICEBOX: &str = "patina-r7-e-icebox";
const SUN_MOD: &str = "patina-r7-e-sun";
const PACK: &str = "patina-r7-e-icebox-things";

/// A game mod `id` on base-logic, its one script `text`.
fn game(dir: &std::path::Path, id: &str, text: &str) {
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
base-logic = \"{}\"

[runtime]
memory = \"scratch\"
",
            id.replace('-', "_"),
            base_pack_req("base-logic"),
        ),
    );
    write(dir, &format!("scripts/{}.pta", id.replace('-', "_")), text);
}

const ICEBOX_SCRIPT: &str =
    "// Things that freeze. This mod has never heard of the sun mod: it only says
// what Freezable means for its things.

// An icicle: frozen for the time it is given, unless it is thawed first.
component Icicle: Freezable {
    sync var frozen = 0
    sync var froze = 0

    fn freeze(duration: time) acts {
        frozen = 1
        froze += 1
        start melt(duration)
    }

    fn thaw() acts {
        if frozen == 0 { return }
        frozen = 0
        emit thawed()
    }

    fn is_frozen() -> bool => frozen == 1

    fn melt(duration: time) {
        wait duration
        thaw()
    }
}

// A pebble: it counts what is done to it, and leaves `is_frozen` to the trait's default.
component Pebble: Freezable {
    sync var froze = 0
    sync var thaws = 0

    fn freeze(duration: time) acts {
        froze += 1
    }

    fn thaw() acts {
        thaws += 1
    }
}

// Hears the icicle's `thawed`, the event Freezable declares and the icicle raises.
component IcicleLog {
    needs icicle: Icicle
    sync var thaws = 0

    on icicle.thawed {
        thaws += 1
    }
}
";

const SUN_SCRIPT: &str =
    "// A game's frost and sun: it freezes and thaws whatever near it says it can
// freeze, whichever mod that is from.

// Freezes everything near it that can freeze, for two seconds.
component Frost {
    sync var froze = 0

    on use(user: Player) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            thing.freeze(2s)
            froze += 1
        }
    }
}

// Thaws everything near it that can freeze, counting first what says it is frozen.
component Sun {
    sync var frozen = 0
    sync var thawed = 0

    on use(user: Player) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            if thing.is_frozen() {
                frozen += 1
            }
            thing.thaw()
            thawed += 1
        }
    }
}

// Hears `thawed` from whatever offers Freezable, in any mod: how often, and 1 if the
// thing then says it is not frozen (10 if it says it still is).
component ThawWatch {
    sync var heard = 0
    sync var last = 0

    on Freezable.thawed(thing: Freezable) {
        heard += 1
        last = if thing.is_frozen() { 10 } else { 1 }
    }
}
";

/// What a test of the icebox's offerers and the sun mod's users has running.
struct Rig {
    server: Server,
    ada: manifold_mod_test::Client,
    body: u64,
    at: glam::Vec3,
    _tmp: tempfile::TempDir,
}

/// A game mod `id` on base-logic, its one script `text`.
fn game(dir: &std::path::Path, id: &str, text: &str) {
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
base-logic = \"{}\"

[runtime]
memory = \"scratch\"
",
            id.replace('-', "_"),
            base_pack_req("base-logic"),
        ),
    );
    write(dir, &format!("scripts/{}.pta", id.replace('-', "_")), text);
}

const ICEBOX_SCRIPT: &str =
    "// Things that burn and things that run on power. This mod has never heard of
// the sun_mod mod: it only says what Burnable and Powered mean for its things.

// A bale of hay: it burns for the time it is lit, unless it is put out first.
component Haybale: Burnable {
    sync var burning = 0
    sync var lit = 0

    fn ignite(duration: time) acts {
        burning = 1
        lit += 1
        start burn_out(duration)
    }

    fn extinguish() acts {
        if burning == 0 { return }
        burning = 0
        emit extinguished()
    }

    fn is_burning() -> bool => burning == 1

    fn burn_out(duration: time) {
        wait duration
        extinguish()
    }
}

// A wick: it counts what is done to it, and leaves `is_burning` to the trait's default.
component Wick: Burnable {
    sync var lit = 0
    sync var douses = 0

    fn ignite(duration: time) acts {
        lit += 1
    }

    fn extinguish() acts {
        douses += 1
    }
}

// Hears the bale's `extinguished`, the event Burnable declares and the bale raises.
component BaleLog {
    needs bale: Haybale
    sync var outs = 0

    on bale.extinguished {
        outs += 1
    }
}

// A lamp: on or off. `on` is a word of the language, so its body names the value
// (`on state`; callers still write `on:`).
component Lamp: Powered {
    sync var shining = 0

    fn power(on state: bool) acts {
        shining = if state { 1 } else { 0 }
        emit power_changed(state)
    }

    fn is_powered() -> bool => shining == 1
}

// Hears the lamp's `power_changed`, the event Powered declares, with its value.
component LampLog {
    needs lamp: Lamp
    sync var ons = 0
    sync var offs = 0

    on lamp.power_changed(state: bool) {
        if state {
            ons += 1
        } else {
            offs += 1
        }
    }
}

// A fan: it counts its switchings, and leaves `is_powered` to the trait's default.
component Fan: Powered {
    sync var switched = 0

    fn power(on state: bool) acts {
        switched += 1
    }
}
";

const SUN_SCRIPT: &str =
    "// A game's sun_mod and power: it lights, puts out and switches whatever near it says
// it can burn or runs on power, whichever mod that is from.

// Lights everything near it that can burn, for two seconds.
component Torch {
    sync var lit = 0

    on use(user: Player) {
        for thing in world.all(Burnable, within: 6m, of: entity.position) {
            thing.ignite(2s)
            lit += 1
        }
    }
}

// Puts out everything near it that can burn, counting first what says it is burning.
component Bucket {
    sync var burning = 0
    sync var doused = 0

    on use(user: Player) {
        for thing in world.all(Burnable, within: 6m, of: entity.position) {
            if thing.is_burning() {
                burning += 1
            }
            thing.extinguish()
            doused += 1
        }
    }
}

// Each use switches everything near it that runs on power: on, then off.
component Switch {
    var going = false
    sync var flips = 0
    sync var reached = 0

    on use(user: Player) {
        going = !going
        flips += 1
        for thing in world.all(Powered, within: 6m, of: entity.position) {
            thing.power(going)
            reached += 1
        }
    }
}

// Hears `power_changed` from whatever offers Powered, in any mod, with its value: the
// last one heard, 1 for on and 2 for off, and 10 more if the thing says otherwise.
component PowerWatch {
    sync var heard = 0
    sync var last = 0

    on Powered.power_changed(thing: Powered, state: bool) {
        heard += 1
        last = if state { 1 } else { 2 }
        if thing.is_powered() != state {
            last += 10
        }
    }
}

// Counts what near it says it is powered.
component Meter {
    sync var powered = 0

    on use(user: Player) {
        powered = 0
        for thing in world.all(Powered, within: 6m, of: entity.position) {
            if thing.is_powered() {
                powered += 1
            }
        }
    }
}
";

/// The icebox and the sun mod built on base-logic and booted, ada joined.
fn rig() -> Rig {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let base = base_packs(&["base-logic"]);
    let icebox = tmp.path().join(ICEBOX);
    game(&icebox, ICEBOX, ICEBOX_SCRIPT);
    Session::open(&icebox, &base)
        .build()
        .unwrap_or_else(|e| panic!("the icebox builds against base-logic: {e:#?}"));
    let sun_mod = tmp.path().join(SUN_MOD);
    game(&sun_mod, SUN_MOD, SUN_SCRIPT);
    Session::open(&sun_mod, &base)
        .build()
        .unwrap_or_else(|e| panic!("the sun mod builds against base-logic: {e:#?}"));

    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    let archetype = |name: &str, parts: &[&str]| {
        let listed: String = parts
            .iter()
            .map(|p| format!("        \"{p}\": (),\n        \"{p}--public\": (),\n"))
            .collect();
        write(
            &players,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
{listed}    }})
"
            ),
        );
    };
    archetype(
        "icicle",
        &[
            "patina-r7-e-icebox:icicle",
            "patina-r7-e-icebox:icicle_log",
            "patina-r7-e-sun:thaw_watch",
        ],
    );
    archetype("pebble", &["patina-r7-e-icebox:pebble"]);
    archetype("frost", &["patina-r7-e-sun:frost"]);
    archetype("sun", &["patina-r7-e-sun:sun"]);

    let mut test = ModTest::at(&sun_mod);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&icebox)
        .with_dev_mod(repo().join("tests/mods/test-patina"))
        .with_dev_mod(&players)
        .boot()
        .expect("the icebox, the sun mod and base-logic boot");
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
    Rig {
        server,
        ada,
        body,
        at,
        _tmp: tmp,
    }
}

impl Rig {
    fn spawn(&mut self, archetype: &str, at: glam::Vec3) -> u64 {
        let e = support::spawn(&mut self.server, &format!("{PACK}:{archetype}"), at);
        self.server.step_with(&mut [&mut self.ada], 2).unwrap();
        e
    }

    /// Ada uses `thing`, and the server runs what that does.
    fn use_it(&mut self, thing: u64) {
        support::use_entity(&mut self.server, self.body, thing);
        self.server.step_with(&mut [&mut self.ada], 4).unwrap();
    }

    /// The synced ints of `part` (a component key of either mod) on `e`.
    fn ints(&mut self, e: u64, part: &str) -> Vec<i64> {
        ints(&support::part(
            &mut self.server,
            e,
            &format!("{part}--public"),
        ))
    }

    fn done(mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
        self.server.shutdown().unwrap();
    }
}

#[test]
fn a_game_thaws_what_any_mod_says_can_freeze() {
    let mut r = rig();
    let at = r.at;
    let icicle = r.spawn("icicle", at);
    let pebble = r.spawn("pebble", at);
    let far = r.spawn("icicle", at + glam::Vec3::new(20.0, 0.0, 0.0));
    let frost = r.spawn("frost", at);
    let sun = r.spawn("sun", at);
    const ICICLE: &str = "patina-r7-e-icebox:icicle";
    const PEBBLE: &str = "patina-r7-e-icebox:pebble";
    const LOG: &str = "patina-r7-e-icebox:icicle_log";
    const WATCH: &str = "patina-r7-e-sun:thaw_watch";
    const SUN: &str = "patina-r7-e-sun:sun";

    // The frost freezes the icicle and the pebble in range, through the trait.
    r.use_it(frost);
    assert_eq!(
        r.ints(frost, "patina-r7-e-sun:frost"),
        [2],
        "two things frozen"
    );
    assert_eq!(r.ints(icicle, ICICLE), [1, 1], "the icicle frozen, once");
    assert_eq!(r.ints(pebble, PEBBLE), [1, 0], "the pebble frozen");
    assert_eq!(r.ints(far, ICICLE), [0, 0], "the far icicle out of range");

    // The sun: the icicle says it is frozen, the pebble the default (false); both thawed.
    r.use_it(sun);
    assert_eq!(
        r.ints(sun, SUN),
        [1, 2],
        "one frozen by its own word, two thawed"
    );
    assert_eq!(r.ints(icicle, ICICLE), [0, 1], "the icicle thawed");
    assert_eq!(r.ints(pebble, PEBBLE), [1, 1], "the pebble thawed");
    assert_eq!(r.ints(icicle, LOG), [1], "its `thawed` heard by its needer");
    assert_eq!(
        r.ints(icicle, WATCH),
        [1, 1],
        "and by the sun mod, from the trait, the thing no longer frozen"
    );

    // Frozen again, the icicle melts by itself after the frost's two seconds.
    r.use_it(frost);
    assert_eq!(r.ints(icicle, ICICLE), [1, 2], "frozen again");
    let rate = support::tick_rate(&mut r.server);
    r.server
        .step_with(&mut [&mut r.ada], 2 * rate + 10)
        .unwrap();
    assert_eq!(r.ints(icicle, ICICLE), [0, 2], "melted");
    assert_eq!(r.ints(icicle, LOG), [2], "and heard thawing");
    assert_eq!(r.ints(icicle, WATCH), [2, 1]);

    // A sun on nothing frozen: nothing says it is, and the icicle raises nothing.
    r.use_it(sun);
    assert_eq!(r.ints(sun, SUN), [1, 4]);
    assert_eq!(r.ints(icicle, LOG), [2], "nothing to thaw, nothing heard");
    assert_eq!(r.ints(far, LOG), [0], "the far icicle never froze");
    r.done();
}
