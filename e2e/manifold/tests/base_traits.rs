//! base-logic's `Burnable` and `Powered` (the owner's item 683, base-logic 0.3.0) used
//! by games: two mods that know nothing of each other, both on base-logic. The hearth
//! offers the traits (a bale and a wick that burn, a lamp and a fan that run on power);
//! the fire mod searches for them (`world.all(Burnable, …)`) and calls them through the
//! trait, as the freeze spell does `Freezable` (rung 8). Each offerer's code is reached
//! by the engine's calls between mods, by ids both compilers derive from base-logic's
//! trait alone.
//!
//! - `a_game_lights_and_puts_out_what_any_mod_says_can_burn`: the torch ignites the
//!   bale and the wick in range and not a bale 20 m off; the bucket counts what was
//!   burning (the bale's own `is_burning`, the wick's the trait's default: false) and
//!   puts both out, the bale raising `extinguished`, which its log hears; lit again,
//!   the bale burns out by itself after the duration the torch gave and is heard again;
//!   a bucket on nothing burning raises nothing.
//! - `a_game_switches_what_any_mod_says_runs_on_power`: the switch powers the lamp and
//!   the fan on, then off; the meter counts what says it is powered (the fan leaves
//!   `is_powered` to the default). `on` is a word of the language, so an offerer names
//!   the value its body reads (`fn power(on state: bool)`, P0225). The lamp raises
//!   `power_changed` with its value (`emit power_changed(state)`), heard with it by a
//!   needer in its own mod (`on lamp.power_changed(state: bool)`) and, in the fire mod,
//!   from whatever offers `Powered` (`on Powered.power_changed(thing: Powered, state:
//!   bool)`); the fan raises nothing (a trait's event carries its values, 2026-12-04).

mod support;

use manifold_mod_test::{ModTest, Server, ServeOptions};
use support::{Session, base_pack_req, base_packs, home, ints, player_pack, repo, write};

const HEARTH: &str = "patina-e2e-hearth";
const FIRE: &str = "patina-e2e-fire";
const PACK: &str = "patina-e2e-hearth-things";

/// What a test of the hearth's offerers and the fire mod's users has running.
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

const HEARTH_SCRIPT: &str = "// Things that burn and things that run on power. This mod has never heard of
// the fire mod: it only says what Burnable and Powered mean for its things.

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

const FIRE_SCRIPT: &str = "// A game's fire and power: it lights, puts out and switches whatever near it says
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

/// The hearth and the fire mod built on base-logic and booted, ada joined.
fn rig() -> Rig {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let base = base_packs(&["base-logic"]);
    let hearth = tmp.path().join(HEARTH);
    game(&hearth, HEARTH, HEARTH_SCRIPT);
    Session::open(&hearth, &base)
        .build()
        .unwrap_or_else(|e| panic!("the hearth builds against base-logic: {e:#?}"));
    let fire = tmp.path().join(FIRE);
    game(&fire, FIRE, FIRE_SCRIPT);
    Session::open(&fire, &base)
        .build()
        .unwrap_or_else(|e| panic!("the fire mod builds against base-logic: {e:#?}"));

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
        "bale",
        &[
            "patina-e2e-hearth:haybale",
            "patina-e2e-hearth:bale_log",
        ],
    );
    archetype("wick", &["patina-e2e-hearth:wick"]);
    archetype(
        "lamp",
        &[
            "patina-e2e-hearth:lamp",
            "patina-e2e-hearth:lamp_log",
            "patina-e2e-fire:power_watch",
        ],
    );
    archetype("fan", &["patina-e2e-hearth:fan"]);
    archetype("torch", &["patina-e2e-fire:torch"]);
    archetype("bucket", &["patina-e2e-fire:bucket"]);
    archetype("switch", &["patina-e2e-fire:switch"]);
    archetype("meter", &["patina-e2e-fire:meter"]);

    let mut test = ModTest::at(&fire);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&hearth)
        .with_dev_mod(repo().join("tests/mods/test-patina"))
        .with_dev_mod(&players)
        .boot()
        .expect("the hearth, the fire mod and base-logic boot");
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
        ints(&support::part(&mut self.server, e, &format!("{part}--public")))
    }

    fn done(mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
        self.server.shutdown().unwrap();
    }
}

#[test]
fn a_game_lights_and_puts_out_what_any_mod_says_can_burn() {
    let mut r = rig();
    let at = r.at;
    let bale = r.spawn("bale", at);
    let wick = r.spawn("wick", at);
    let far = r.spawn("bale", at + glam::Vec3::new(20.0, 0.0, 0.0));
    let torch = r.spawn("torch", at);
    let bucket = r.spawn("bucket", at);
    const BALE: &str = "patina-e2e-hearth:haybale";
    const LOG: &str = "patina-e2e-hearth:bale_log";

    // The torch lights the bale and the wick in range, through the trait.
    r.use_it(torch);
    assert_eq!(r.ints(torch, "patina-e2e-fire:torch"), [2], "two things lit");
    assert_eq!(r.ints(bale, BALE), [1, 1], "the bale burns, lit once");
    assert_eq!(r.ints(wick, "patina-e2e-hearth:wick"), [1, 0], "the wick lit");
    assert_eq!(r.ints(far, BALE), [0, 0], "the far bale out of range");

    // The bucket: the bale says it burns, the wick the default (false); both put out.
    r.use_it(bucket);
    assert_eq!(
        r.ints(bucket, "patina-e2e-fire:bucket"),
        [1, 2],
        "one burning by its own word, two doused"
    );
    assert_eq!(r.ints(bale, BALE), [0, 1], "the bale is out");
    assert_eq!(r.ints(bale, LOG), [1], "its `extinguished` was heard");
    assert_eq!(r.ints(wick, "patina-e2e-hearth:wick"), [1, 1], "the wick doused");

    // Lit again, the bale burns out by itself after the torch's two seconds.
    r.use_it(torch);
    assert_eq!(r.ints(bale, BALE), [1, 2], "burning again");
    let rate = support::tick_rate(&mut r.server);
    r.server
        .step_with(&mut [&mut r.ada], 2 * rate + 10)
        .unwrap();
    assert_eq!(r.ints(bale, BALE), [0, 2], "burned out");
    assert_eq!(r.ints(bale, LOG), [2], "and heard going out");

    // A bucket on nothing burning: nothing says it burns, and the bale raises nothing.
    r.use_it(bucket);
    assert_eq!(r.ints(bucket, "patina-e2e-fire:bucket"), [1, 4]);
    assert_eq!(r.ints(bale, LOG), [2], "nothing to put out, nothing heard");
    assert_eq!(r.ints(far, LOG), [0], "the far bale never burned");
    r.done();
}

#[test]
fn a_game_switches_what_any_mod_says_runs_on_power() {
    let mut r = rig();
    let at = r.at;
    let lamp = r.spawn("lamp", at);
    let fan = r.spawn("fan", at);
    let switch = r.spawn("switch", at);
    let meter = r.spawn("meter", at);
    const LAMP: &str = "patina-e2e-hearth:lamp";
    const LOG: &str = "patina-e2e-hearth:lamp_log";
    const WATCH: &str = "patina-e2e-fire:power_watch";

    // Before: nothing says it is powered.
    r.use_it(meter);
    assert_eq!(r.ints(meter, "patina-e2e-fire:meter"), [0]);

    // On: the lamp shines, the fan is switched.
    r.use_it(switch);
    assert_eq!(r.ints(switch, "patina-e2e-fire:switch"), [1, 2], "both reached");
    assert_eq!(r.ints(lamp, LAMP), [1], "the lamp is on");
    assert_eq!(r.ints(fan, "patina-e2e-hearth:fan"), [1], "the fan switched");
    // The lamp raised `power_changed(on: true)`: its needer heard it on, and the fire
    // mod heard it from the thing, which says it is powered.
    assert_eq!(r.ints(lamp, LOG), [1, 0], "heard on, with its value");
    assert_eq!(r.ints(lamp, WATCH), [1, 1], "heard on from the trait");
    // The lamp says it is powered; the fan the trait's default, false.
    r.use_it(meter);
    assert_eq!(r.ints(meter, "patina-e2e-fire:meter"), [1]);

    // Off: the lamp goes out.
    r.use_it(switch);
    assert_eq!(r.ints(switch, "patina-e2e-fire:switch"), [2, 4]);
    assert_eq!(r.ints(lamp, LAMP), [0], "the lamp is off");
    assert_eq!(r.ints(fan, "patina-e2e-hearth:fan"), [2]);
    assert_eq!(r.ints(lamp, LOG), [1, 1], "heard off");
    assert_eq!(r.ints(lamp, WATCH), [2, 2], "heard off from the trait");
    r.use_it(meter);
    assert_eq!(r.ints(meter, "patina-e2e-fire:meter"), [0]);
    r.done();
}
