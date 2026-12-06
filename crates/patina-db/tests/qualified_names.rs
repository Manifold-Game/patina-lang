//! Round 3, names: how code names another mod's things and the engine's, as the owner
//! decided on 2026-12-04 (docs/verification-2026-12-04.md, questions 5-7, and the
//! type two dependencies share).
//!
//! - A mod id with `-` is written with `_` in code (`import base_logic.Zone`,
//!   `if mod base_logic`, `base_logic.Zone`); an id with `_` and one with `-` that
//!   meet are P0609, naming both.
//! - `engine.Loot` is the engine's type the mod's own `Loot` hides.
//! - After a qualified query the value carries the qualification: `belt.Conveyor`.
//! - A type two dependencies share, written bare, is P0609 where used; qualifying it
//!   or importing it says which.
//! - A data file names a struct by its own name, as the engine reads it: the kind's
//!   mod's first, then the others the field takes. A dependency's `pub type` names
//!   its own types, whatever the mod holds them as.
//!
//! Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use review_backend_support::*;

/// Build mod `id` (in `namespace`, if any) from `files` against `deps`, and give its
/// surface.
fn provider(
    backend: &Arc<Backend>,
    id: &str,
    namespace: Option<&str>,
    files: &[(&str, &str)],
    deps: Vec<patina_sema::Interface>,
) -> patina_sema::Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_namespace(namespace.map(str::to_string));
    for (path, text) in files {
        db.set_file(&format!("scripts/{path}"), text.to_string());
    }
    db.set_interfaces(deps);
    let b = db.build(id, &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{id} builds: {errors:#?}");
    db.interface(id)
}

/// Build the dependent `game` from `text`, against `surfaces`, `optional` among them.
fn dependent(
    backend: &Arc<Backend>,
    text: &str,
    surfaces: Vec<patina_sema::Interface>,
    optional: &[&str],
) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.set_optional_deps(
        optional
            .iter()
            .map(|s| s.to_string())
            .collect::<BTreeSet<_>>(),
    );
    db.build(MOD, &Default::default())
}

fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

fn diagnostics(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// base-logic, the base library's, built from its own `Zone` as the base checkout
/// has it: a real dependency whose id has a `-`.
fn base_logic(backend: &Arc<Backend>) -> patina_sema::Interface {
    let zone = read_base("base-logic/scripts/zone.pta");
    provider(
        backend,
        "base-logic",
        Some("base"),
        &[("zone.pta", &zone)],
        Vec::new(),
    )
}

// ---- 5: a mod id with `-` is written with `_` -------------------------------------

#[test]
fn a_hyphenated_dependency_is_named_with_an_underscore() {
    let Some(backend) = backend() else { return };
    let logic = base_logic(&backend);
    let b = dependent(
        &backend,
        "import base_logic.Zone as Hill

component Referee {
    needs zone: base_logic.Zone
    sync var held = 0

    on use(by: Player) {
        if zone.holds(by) { held += 1 }
        held += world.count(base_logic.Zone)
        for hill in world.all(Hill) {
            if hill.Hill.holds(by) { held += 1 }
        }
    }
}
",
        vec![logic],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
}

#[test]
fn if_mod_names_an_optional_hyphenated_dependency_with_an_underscore() {
    let Some(backend) = backend() else { return };
    let logic = base_logic(&backend);
    let b = dependent(
        &backend,
        "component Referee {
    sync var zones = 0

    on use(by: Player) {
        if mod base_logic {
            zones = world.count(base_logic.Zone)
        }
    }
}
",
        vec![logic],
        &["base-logic"],
    );
    assert_eq!(diagnostics(&b), vec![]);
}

#[test]
fn the_hyphen_itself_is_no_name_in_code() {
    let Some(backend) = backend() else { return };
    let logic = base_logic(&backend);
    // `base-logic.Zone` reads as a subtraction: the id is written `base_logic`.
    let b = dependent(
        &backend,
        "component Referee {
    needs zone: base_logic.Zone
    sync var n = 0

    on use(by: Player) {
        n = world.count(base_logic.Zone)
    }
}
",
        vec![logic],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
}

#[test]
fn an_underscore_id_and_a_hyphen_id_that_meet_are_one_error_naming_both() {
    let Some(backend) = backend() else { return };
    let logic = base_logic(&backend);
    let other = provider(
        &backend,
        "base_logic",
        None,
        &[(
            "gate.pta",
            "pub component Gate {\n    pub var open = false\n}\n",
        )],
        Vec::new(),
    );
    let b = dependent(
        &backend,
        "component Referee {
    needs zone: base_logic.Zone
}
",
        vec![logic, other],
        &[],
    );
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0609");
    assert!(
        errs[0].1.contains("`base-logic`") && errs[0].1.contains("`base_logic`"),
        "{errs:#?}"
    );
    // So is an `import` and an `if mod` naming it.
    let b = dependent(
        &backend,
        "import base_logic.Gate

component Referee {
    on use(by: Player) {
        if mod base_logic { }
    }
}
",
        vec![base_logic(&backend), {
            provider(
                &backend,
                "base_logic",
                None,
                &[(
                    "gate.pta",
                    "pub component Gate {\n    pub var open = false\n}\n",
                )],
                Vec::new(),
            )
        }],
        &["base_logic"],
    );
    let codes: Vec<_> = errors(&b).into_iter().map(|(c, _)| c).collect();
    assert_eq!(codes, vec!["P0609", "P0609"], "{:#?}", errors(&b));
}

// ---- 6: `engine.` reaches the engine's type the mod's own hides ---------------------

const LOOT: &str = "struct Loot {
    table: LootTable
}

component Chest {
    let table: LootTable = @game:nightbloom_ripe

    on use(by: Player) {
        let reward = Loot(table)
        for stack in engine.Loot.roll(reward.table) { by.receive(stack) }
    }
}
";

#[test]
fn engine_reaches_the_type_the_mods_own_hides() {
    let Some(backend) = backend() else { return };
    let b = build(&backend, &[("chest.pta", LOOT)]);
    assert_eq!(errors(&b), vec![]);
}

#[test]
fn the_bare_name_is_the_mods_own_and_the_error_offers_engine() {
    let Some(backend) = backend() else { return };
    let src = LOOT.replace("engine.Loot.roll", "Loot.roll");
    let b = build(&backend, &[("chest.pta", &src)]);
    let errs: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].code, "P0205");
    assert!(
        errs[0].help.iter().any(|h| h.contains("engine.Loot.roll")),
        "{errs:#?}"
    );
}

#[test]
fn engine_names_the_engines_type_where_a_type_is_written_and_its_cases() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "herald.pta",
            "enum Style { loud, quiet }

struct Notice {
    style: engine.Style = .hint
    mine: Style = .quiet
}

component Herald {
    on use(by: Player) {
        let n = Notice()
        let s: engine.Style = engine.Style.title
        by.tell(\"Hear ye\", as: s)
        by.tell(\"Hear ye\", as: n.style)
        if n.mine == Style.quiet { by.tell(\"psst\", as: engine.Style.hint) }
    }
}
",
        )],
    );
    assert_eq!(errors(&b), vec![]);
}

/// A mod's enum whose cases carry values may take the name of the engine's (`Step`,
/// whose cases carry a velocity and a reason): the bare name is the mod's, with its
/// cases and values; `engine.Step` is the engine's, which a motion's `step` gives
/// [the owner's decision, 2026-11-14; P0404].
const STEPS: &str = "enum Step { pace(count: int), rest }

pub struct Stay: Motion {
    fn step(body: Body, input: StepInput) -> engine.Step {
        if input.step > 2 {
            return .end(.arrived)
        }
        return .keep(body.velocity)
    }
}

component Walker {
    var paces = 0

    fn walked(s: Step) -> int => match s {
        .pace(n) => n
        .rest => 0
    }

    on use(by: Player) {
        paces += walked(.pace(count: 3))
        paces += walked(Step.rest)
        let ended: engine.Step = .end(why: .stopped)
        match ended {
            .end(why) => { if why == .stopped { paces += 1 } }
            .keep(_) => {}
        }
        entity.motion.start(Stay())
    }
}
";

#[test]
fn a_mods_enum_with_values_takes_an_engine_enums_name() {
    let Some(backend) = backend() else { return };
    let b = build(&backend, &[("walker.pta", STEPS)]);
    assert_eq!(errors(&b), vec![]);
    let linked = b.linked.expect("a component");
    assert!(
        linked.pir.function("Stay.step").is_some(),
        "the motion's step"
    );
}

/// Where the two meet in one message, the engine's is "the engine's Step".
#[test]
fn a_message_names_the_engines_enum_the_mods_own_hides() {
    let Some(backend) = backend() else { return };
    let src = STEPS.replace(
        "        entity.motion.start(Stay())\n",
        "        let mine: Step = ended\n        entity.motion.start(Stay())\n",
    );
    let b = build(&backend, &[("walker.pta", &src)]);
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert!(errs[0].1.contains("the engine's Step"), "{errs:#?}");
}

#[test]
fn engine_names_no_type_the_engine_does_not_have() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "x.pta",
            "component X {\n    fn f(a: engine.Nothing) { }\n}\n",
        )],
    );
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0201");
    assert!(
        errs[0].1.contains("the engine has no type `Nothing`"),
        "{errs:#?}"
    );
}

// ---- 7: a qualified query's value carries the qualification -----------------------

const BELTS: &str = "pub component Conveyor {
    pub var speed = 2

    pub fn slow() {
        if speed > 0 { speed -= 1 }
    }
}
";

const CARTS: &str = "pub component Conveyor {
    pub var carts = 0

    pub fn slow() {
        carts = 0
    }
}
";

fn two_conveyors(backend: &Arc<Backend>) -> Vec<patina_sema::Interface> {
    vec![
        provider(
            backend,
            "beltworks",
            None,
            &[("conveyor.pta", BELTS)],
            Vec::new(),
        ),
        provider(
            backend,
            "minecarts",
            None,
            &[("conveyor.pta", CARTS)],
            Vec::new(),
        ),
    ]
}

#[test]
fn after_a_qualified_query_the_bare_name_is_the_one_queried() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "component BeltChill {
    on use(player: Player) {
        for belt in world.all(beltworks.Conveyor) {
            belt.Conveyor.slow()
        }
        for cart in world.all(minecarts.Conveyor) {
            cart.Conveyor.slow()
        }
    }
}
",
        two_conveyors(&backend),
        &[],
    );
    assert_eq!(errors(&b), vec![]);
}

#[test]
fn a_value_that_carries_no_qualification_is_still_the_clash() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "component BeltChill {
    on use(player: Player) {
        player.Conveyor.slow()
    }
}
",
        two_conveyors(&backend),
        &[],
    );
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0609");
}

// ---- A type two dependencies share: a type table per mod ----------------------------

const ONE: &str = "pub enum Mood { calm, cross }
pub struct Pos { x: int, y: int }
pub trait Glow {
    fn glow() acts
}

pub component Heart: Glow {
    pub var felt = 0

    pub fn feel(m: Mood) {
        if m == .cross { felt += 1 }
    }

    pub fn at() -> Pos {
        return Pos(x: felt, y: 0)
    }

    fn glow() acts {
        felt = 0
    }
}
";

const TWO: &str = "pub enum Mood { glad, sad, mad }
pub struct Pos { x: int, y: int, z: int }
pub trait Glow {
    fn glow() acts
}

pub component Soul: Glow {
    pub var felt = 0

    pub fn feel(m: Mood) {
        if m == .mad { felt += 1 }
    }

    fn glow() acts {
        felt = 2
    }
}
";

fn two_moods(backend: &Arc<Backend>) -> Vec<patina_sema::Interface> {
    vec![
        provider(backend, "one", None, &[("one.pta", ONE)], Vec::new()),
        provider(backend, "two", None, &[("two.pta", TWO)], Vec::new()),
    ]
}

#[test]
fn a_type_two_dependencies_share_is_named_by_its_mod_or_an_import() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "import two.Mood as Feeling

component Moody {
    needs heart: Heart
    needs soul: Soul
    sync var seen = 0

    fn rank(m: one.Mood) -> int {
        return match m {
            .calm => 0
            .cross => 1
            else => 2
        }
    }

    on use(by: Player) {
        heart.feel(one.Mood.cross)
        heart.feel(.calm)
        soul.feel(.glad)
        let f: Feeling = Feeling.sad
        soul.feel(f)
        let p = one.Pos(x: 1, y: 2)
        let q: two.Pos = two.Pos(x: 1, y: 2, z: 3)
        seen = rank(.cross) + p.x + q.z + heart.at().x
        seen += world.count(one.Glow)
        for g in world.all(two.Glow) {
            g.glow()
        }
    }
}
",
        two_moods(&backend),
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    linked(b);
}

#[test]
fn a_type_two_dependencies_share_written_bare_is_p0609_where_used() {
    let Some(backend) = backend() else { return };
    for (src, at) in [
        ("component C {\n    fn f(m: Mood) { }\n}\n", "Mood"),
        (
            "component C {\n    on use(by: Player) {\n        let m = Mood.calm\n    }\n}\n",
            "Mood",
        ),
        (
            "component C {\n    on use(by: Player) {\n        let p = Pos(x: 1, y: 2)\n    }\n}\n",
            "Pos",
        ),
    ] {
        let b = dependent(&backend, src, two_moods(&backend), &[]);
        let errs: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
        assert_eq!(errs.len(), 1, "{src}\n{errs:#?}");
        assert_eq!(errs[0].code, "P0609", "{src}\n{errs:#?}");
        assert!(
            errs[0]
                .message
                .contains(&format!("`{at}` is a type of both `one` and `two`")),
            "{errs:#?}"
        );
        assert!(
            errs[0]
                .help
                .as_deref()
                .is_some_and(|h| h.contains(&format!("`one.{at}`"))),
            "{errs:#?}"
        );
    }
}

/// A dependency's surface names its own types bare, whatever the mod being built
/// calls its own: the mod's `Mood` is its own in its code, and `one`'s `feel` still
/// takes `one`'s.
#[test]
fn a_dependencys_surface_names_its_own_types_whatever_the_mod_calls_its_own() {
    let Some(backend) = backend() else { return };
    let one = provider(&backend, "one", None, &[("one.pta", ONE)], Vec::new());
    let b = dependent(
        &backend,
        "enum Mood { happy, blue }

component Moody {
    needs heart: Heart
    sync var seen = 0

    on use(by: Player) {
        heart.feel(.cross)
        heart.feel(one.Mood.calm)
        let mine = Mood.blue
        if mine == .blue { seen += 1 }
    }
}
",
        vec![one],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    linked(b);
}

/// The mod holds `one`'s `Mood` as `one.Mood`, and a call between the mods still
/// spells it as `one` does: caller and callee agree on the function's signature.
#[test]
fn a_held_type_is_spelled_as_its_own_mod_spells_it() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/one.pta", ONE.to_string());
    let callee = db
        .build("one", &Default::default())
        .linked
        .expect("one links");
    let offered = declared(&backend, &callee);
    let feel = items(at(&offered, "calls.functions"))
        .iter()
        .find(|f| text(at(f, "name")) == "one::Heart.feel")
        .cloned()
        .expect("one offers feel");
    let caller = linked(dependent(
        &backend,
        "component Moody {
    needs heart: Heart

    on use(by: Player) {
        heart.feel(one.Mood.cross)
    }
}
",
        two_moods(&backend),
        &[],
    ));
    let used = declared(&backend, &caller);
    let uses = items(at(&used, "calls.uses"));
    let call = uses
        .iter()
        .find(|u| text(at(u, "name")) == "one::Heart.feel")
        .unwrap_or_else(|| panic!("the caller uses feel: {uses:?}"));
    assert_eq!(uint(at(call, "signature")), uint(at(&feel, "signature")));
}

/// The scripts of e2e/manifold/tests/qualified_names.rs, built here as they are
/// there: two mods with a `Mood` each, and a game that names each by its mod's id
/// with `_` for `-`, or through an import.
#[test]
fn the_e2e_scripts_build() {
    let Some(backend) = backend() else { return };
    let one = provider(
        &backend,
        "patina-e2e-moods-one",
        None,
        &[(
            "main.pta",
            "pub enum Mood { calm, cross }

pub component Heart {
    sync var felt = 0

    pub fn feel(m: Mood) {
        if m == .cross { felt += 10 } else { felt += 1 }
    }
}
",
        )],
        Vec::new(),
    );
    let two = provider(
        &backend,
        "patina-e2e-moods-two",
        None,
        &[(
            "main.pta",
            "pub enum Mood { glad, sad, mad }

pub component Soul {
    sync var felt = 0

    pub fn feel(m: Mood) {
        if m == .mad { felt += 100 } else { felt += 1 }
    }
}
",
        )],
        Vec::new(),
    );
    let b = dependent(
        &backend,
        "import patina_e2e_moods_two.Mood as Feeling

component Moody {
    needs heart: Heart
    needs soul: Soul
    sync var uses = 0

    on use(user: Entity) {
        uses += 1
        heart.feel(patina_e2e_moods_one.Mood.cross)
        heart.feel(.calm)
        let f: Feeling = Feeling.mad
        soul.feel(f)
    }
}
",
        vec![one, two],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    linked(b);
}

// ---- the type table in data files and a dependency's aliases ---------------------

/// `one` with a trait its `Pos` offers, and an alias of its `Pos`.
const SPOTS: &str = "pub trait Spot {
    fn n() -> int => 0
}

pub struct Pos: Spot {
    x: int
    y: int
}

pub type Place = Pos

pub component Lamp {
    pub var lit = 0
}
";

/// `two`, with a `Pos` of its own that offers nothing.
const PLAIN: &str = "pub struct Pos { x: int, y: int, z: int }

pub component Post {
    pub var n = 0
}
";

fn spots(backend: &Arc<Backend>) -> Vec<patina_sema::Interface> {
    vec![
        provider(backend, "one", None, &[("one.pta", SPOTS)], Vec::new()),
        provider(backend, "two", None, &[("two.pta", PLAIN)], Vec::new()),
    ]
}

/// The game's own kind, `Map`, whose `at` is any struct offering `one`'s `Spot`.
const MAPS: &str = "pub data Map in \"maps/\"

pub struct Map {
    id: string
    at: Spot
}

component Game {
    var n = 0
}
";

/// The game of `text` with data `data` (paths under `data/`), against `surfaces`.
fn with_data(
    backend: &Arc<Backend>,
    text: &str,
    data: &[(&str, &str)],
    surfaces: Vec<patina_sema::Interface>,
) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    for (path, text) in data {
        db.set_data(path, text.to_string());
    }
    db.set_interfaces(surfaces);
    db.build(MOD, &Default::default())
}

/// The mod holds `one`'s `Pos` as `one.Pos` (`two` has one too), and its data file
/// names it `Pos`, as the engine's schema does: the field takes only `one`'s.
#[test]
fn a_data_file_names_a_held_struct_by_its_own_name() {
    let Some(backend) = backend() else { return };
    let b = with_data(
        &backend,
        MAPS,
        &[("maps/a.ron", "Map(id: \"game:a\", at: Pos(x: 1, y: 2))")],
        spots(&backend),
    );
    assert_eq!(errors(&b), vec![]);
    // And it is checked as `one`'s: `two`'s `z` is no field of it.
    let b = with_data(
        &backend,
        MAPS,
        &[(
            "maps/a.ron",
            "Map(id: \"game:a\", at: Pos(x: 1, y: 2, z: 3))",
        )],
        spots(&backend),
    );
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert!(errs[0].1.contains("`z`"), "{errs:#?}");
}

/// The engine reads a data file as it is, and its reader has no name qualified by a
/// mod: `one.Pos(…)` is an error that says the name to write.
#[test]
fn a_data_file_cant_qualify_a_struct_by_its_mod() {
    let Some(backend) = backend() else { return };
    let b = with_data(
        &backend,
        MAPS,
        &[("maps/a.ron", "Map(id: \"game:a\", at: one.Pos(x: 1, y: 2))")],
        spots(&backend),
    );
    assert_eq!(
        errors(&b),
        vec![(
            "P0610",
            "a data file names a struct by its own name: `Pos`, not `one.Pos`".to_string()
        )]
    );
}

/// The mod's own `Pos` hides `one`'s, which the mod holds as `one.Pos`: in the
/// mod's own kind the bare name is the mod's, as the engine reads the mod's schema
/// first.
#[test]
fn in_the_mods_own_kind_its_own_struct_of_the_name_is_the_one_named() {
    let Some(backend) = backend() else { return };
    let own = MAPS.replace(
        "component Game",
        "struct Pos: Spot {
    x: int
    w: int
}

component Game",
    );
    let b = with_data(
        &backend,
        &own,
        &[("maps/a.ron", "Map(id: \"game:a\", at: Pos(x: 1, w: 2))")],
        spots(&backend),
    );
    assert_eq!(errors(&b), vec![]);
}

/// A dependency's `pub type` names its own `Pos`, though the mod holds it as
/// `one.Pos`: `Place` is `one`'s `Pos`, not `two`'s, and not the clash.
#[test]
fn a_dependencys_alias_names_its_own_held_type() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "component Game {
    sync var n = 0

    fn sum(p: Place) -> int => p.x + p.y

    on use(by: Player) {
        n = sum(one.Pos(x: 1, y: 2))
    }
}
",
        spots(&backend),
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    let b = dependent(
        &backend,
        "component Game {
    sync var n = 0

    fn deep(p: Place) -> int => p.z
}
",
        spots(&backend),
        &[],
    );
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0205", "{errs:#?}");
}

/// A motion `Tether` of the mod's own and one of a dependency's: the mod holds the
/// dependency's as `ropes.Tether`, and declares only its own. The dependency's is
/// that mod's to declare, under its own key [P4; X1].
#[test]
fn a_mods_own_motion_named_like_a_dependencys_is_the_only_one_it_declares() {
    let Some(backend) = backend() else { return };
    let tether = |field: &str| {
        format!(
            "pub struct Tether: Motion {{
    anchor: Vec3
    {field}: distance

    fn step(body: Body, input: StepInput) -> Step {{
        let to = anchor - body.position
        if to.length <= {field} {{ return .keep(body.velocity) }}
        return .keep(body.velocity.without(along: to))
    }}
}}
"
        )
    };
    let ropes = provider(
        &backend,
        "ropes",
        None,
        &[("ropes.pta", &tether("reach"))],
        Vec::new(),
    );
    let b = dependent(
        &backend,
        &format!(
            "{}
component Grapple {{
    on use(user: Entity) {{
        entity.motion.start(Tether(anchor: .up, length: 12m))
    }}
}}
",
            tether("length")
        ),
        vec![ropes],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    let linked = b
        .linked
        .unwrap_or_else(|| panic!("the game links: {:?}", b.diagnostics));
    let text = format!("{:?}", declared(&backend, &linked));
    let kinds = text
        .split_once("(\"motion_kinds\", List([")
        .and_then(|(_, rest)| rest.split_once("]))"))
        .map(|(kinds, _)| kinds)
        .unwrap_or_else(|| panic!("no motion kinds: {text}"));
    // One kind, the mod's own `tether` (the engine keys it `game:tether`).
    assert_eq!(kinds.matches("(\"name\", ").count(), 1, "{kinds}");
    assert!(kinds.contains("(\"name\", Str(\"tether\"))"), "{kinds}");
    assert!(!text.contains("ropes"), "{text}");
}

/// A component of one name in a dependency and in another that depends on it (as
/// the questbook's `QuestProgress` and base-quests'), each surface naming its own
/// bare (`party: Entity with QuestProgress`). A third mod depending on both builds:
/// each surface's name is its own mod's. The clash is only where the mod's own
/// code writes the name bare [X1].
#[test]
fn surfaces_sharing_a_component_name_each_name_their_own() {
    let Some(backend) = backend() else { return };
    let progress = "pub component QuestProgress {
    pub var seen = 0

    pub fn arrive() {
        seen += 1
    }

    pub fn share_with(party: Entity with QuestProgress) {
        party.QuestProgress.arrive()
    }
}
";
    let quests = provider(
        &backend,
        "quests",
        None,
        &[("progress.pta", progress)],
        Vec::new(),
    );
    let book = provider(
        &backend,
        "book",
        None,
        &[("progress.pta", progress)],
        vec![quests.clone()],
    );
    let b = dependent(
        &backend,
        "component Reporter {
    var pings = 0

    on use(by: Player) {
        pings += 1
    }
}
",
        vec![quests.clone(), book.clone()],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    // `book`'s `share_with` takes an entity with `book`'s `QuestProgress`.
    let b = dependent(
        &backend,
        "import book.QuestProgress as Progress

component Reporter {
    needs q: book.QuestProgress

    fn pass(e: Entity with Progress) {
        q.share_with(e)
    }
}
",
        vec![quests.clone(), book.clone()],
        &[],
    );
    assert_eq!(errors(&b), vec![]);
    let b = dependent(
        &backend,
        "component Reporter {
    fn f(e: Entity with QuestProgress) { }
}
",
        vec![quests, book],
        &[],
    );
    let errs = errors(&b);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0609", "{errs:#?}");
}
