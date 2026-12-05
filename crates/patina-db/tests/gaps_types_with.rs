//! Type aliases [F12, F13, F16], `with` on a part of the engine's (`Brain`) and a `for`
//! loop's type filter [M8] (verification 2026-12-04, gaps/parser). Without an engine
//! each test passes without building.

mod review_sema_support;
use review_sema_support::{Out, build};

fn probe(src: &str) -> Option<Out> {
    build(&[("scripts/game.pta", src)])
}

fn seen(o: &Out) -> Vec<(&'static str, u32, String, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token, e.message))
        .collect()
}

const CRITTERS: &str = "enum Element { stone, fire }

pub type Critter = Entity with Stats, Mood
type StoneCritter = Critter with Stone
type MaybeCritter = Critter?

pub component Stats {
    pub var element = Element.stone
    pub var health = 100

    pub fn damage(amount: int) {
        health -= amount
    }
}

pub component Mood {
    pub var calm = true
}

component Stone {
    pub var hardness = 3
}
";

#[test]
fn an_alias_is_its_type_and_its_components_wherever_it_is_named() {
    let src = format!(
        "{CRITTERS}
component Trainer {{
    var hits = 0
    var kept: MaybeCritter = none

    fn hit(foe: StoneCritter, by amount: int) {{
        foe.Stats.damage(amount)
    }}

    on use(trainer: Player) {{
        if let foe: StoneCritter = trainer.entity_within(8m) {{
            foe.Stats.damage(40)
            hit(foe, by: foe.Stone.hardness)
        }}
        match trainer.entity_within(8m) {{
            foe: Critter where foe.Stats.element == Element.stone => foe.Stats.damage(40)
            foe: Critter => foe.Stats.damage(10)
            Critter => trainer.tell(\"A critter.\")
            else => trainer.tell(\"Nothing to hit.\")
        }}
    }}
}}
"
    );
    let Some(o) = probe(&src) else { return };
    o.clean();
    let use_fn = o.pir("Trainer.use");
    for c in ["Stats", "Mood", "Stone"] {
        assert!(
            use_fn.contains(&format!("patina.has.{c}")),
            "{c}:\n{use_fn}"
        );
    }
}

#[test]
fn a_handlers_parameter_may_be_an_alias() {
    let Some(o) = probe(
        "type Trainer = Player with Party

component Party {
    pub var caught = 0

    on use(trainer: Trainer) {
        trainer.Party.catch()
    }

    pub fn catch() {
        caught += 1
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn what_an_alias_refuses() {
    let Some(o) = probe(
        "type Player = Entity with Stats
type Critter = Entity with Stats
type Critter = Entity with Stats
type Loop = Again
type Again = Loop
type Ghost = Spectre with Stats
type Odd = Entity with Stats, Nothing

component Stats {
    pub var health = 100

    pub fn hurt() {
        health -= 1
    }
}

component Uses {
    on use(user: Player) {
        if let a: Odd = user.entity_within(8m) {
            a.Stats.hurt()
        }
        if let b: Odd = user.entity_within(8m) {
            b.Stats.hurt()
        }
    }
}
",
    ) else {
        return;
    };
    let mut e = seen(&o);
    e.sort_by_key(|x| x.1);
    assert_eq!(
        e,
        [
            (
                "P0404",
                1,
                "Player".to_string(),
                "`Player` is already a type's name, so a type alias can't take it".to_string()
            ),
            (
                "P0404",
                3,
                "Critter".to_string(),
                "`Critter` is declared twice".to_string()
            ),
            (
                "P0201",
                4,
                "Loop".to_string(),
                "`Loop` names itself, so it names no type".to_string()
            ),
            (
                "P0201",
                6,
                "Spectre".to_string(),
                "there is no type `Spectre`".to_string()
            ),
            // Said once, at the alias, though two lines use it.
            (
                "P0210",
                7,
                "Nothing".to_string(),
                "there is no component `Nothing`".to_string()
            ),
        ]
    );
}

#[test]
fn a_pub_alias_names_only_what_is_pub() {
    // A `pub type` is on the surface: what it names is `pub` all the way down, as a
    // `pub struct`'s fields are (P0417) [F12, X4; the owner's decision, 2026-12-04].
    // A part of the engine's (`Brain`) is no component of the mod's, and a private
    // alias names what it likes.
    let Some(o) = probe(
        "struct Tag {
    n: int
}

pub type Critter = Entity with Stats, Mood, Brain
pub type Tagged = [Tag]
pub type Listed = [Entity with Mood]
type Mine = Entity with Mood

pub component Stats {
    pub var health = 100
}

component Mood {
    pub var calm = true
}
",
    ) else {
        return;
    };
    let mut e = seen(&o);
    e.sort_by_key(|x| x.1);
    let private = |line, name: &str, owner: &str| {
        (
            "P0417",
            line,
            name.to_string(),
            format!(
                "`{owner}` is `pub`, and `{name}` isn't: another mod couldn't say what it names"
            ),
        )
    };
    assert_eq!(
        e,
        [
            private(5, "Mood", "Critter"),
            private(6, "Tag", "Tagged"),
            private(7, "Mood", "Listed"),
        ]
    );
}

#[test]
fn an_engine_part_is_a_with_the_checker_takes() {
    // `Brain` is the engine's part a creature carries: `with Brain` checks, and the
    // build asks the engine whether an entity has one (`brain.has-brain`) [F12, F13].
    let Some(o) = probe(
        "type Creature = Entity with Brain

component Tamer {
    on use(user: Player) {
        if let c: Creature = user.entity_within(8m) {
            c.Brain.keep_awake = true
        }
    }
}
",
    ) else {
        return;
    };
    let e = seen(&o);
    assert!(e.is_empty(), "{e:#?}");
}

#[test]
fn a_for_loop_runs_for_the_items_its_filter_matches() {
    let Some(o) = probe(
        "component Chill {
    pub var cold = 0

    pub fn chill() {
        cold += 1
    }
}

component Hill {
    var entities: [Entity] = []
    var chilled = 0

    on touch(other: Entity) {
        entities.add(other)
    }

    on use(player: Player) {
        for foe: Entity with Chill in entities {
            foe.Chill.chill()
            chilled += 1
        }
        for n: int in [3, 2, 1] {
            chilled += n
        }
        for i: int in 1..3 {
            chilled += i
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let use_fn = o.pir("Hill.use");
    assert!(use_fn.contains("patina.has.Chill"), "{use_fn}");
}

#[test]
fn what_a_loops_filter_refuses() {
    let Some(o) = probe(
        "pub trait Cold {
    fn chill()
}

component Hill {
    var entities: [Entity] = []
    var n = 0

    on use(player: Player) {
        for s: string in [1, 2] {
            n += 1
        }
        for k: int with Hill in [1, 2] {
            n += 1
        }
        for e: Entity with Cold in entities {
            n += 1
        }
        for e: Entity with Nothing in entities {
            n += 1
        }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            (
                "P0906",
                10,
                "string".to_string(),
                "this loop's items are an int, so its filter can't be a string".to_string()
            ),
            (
                "P0906",
                13,
                "int with Hill".to_string(),
                "only an entity carries components, and this loop's items are an int".to_string()
            ),
            (
                "P0906",
                16,
                "Cold".to_string(),
                "`Cold` is a trait: a loop's filter names components".to_string()
            ),
            (
                "P0210",
                19,
                "Nothing".to_string(),
                "there is no component `Nothing`".to_string()
            ),
        ]
    );
}

#[test]
fn a_pub_alias_is_on_the_surface_and_a_dependent_names_it() {
    let Some(backend) = review_sema_support::backend() else {
        return;
    };
    let build_in = |module: &str, text: &str, surfaces: Vec<patina_sema::Interface>| {
        let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
        db.set_assets(review_sema_support::assets());
        db.set_uses(vec!["entity.others".to_string()]);
        db.set_file(&format!("scripts/{module}.pta"), text.to_string());
        db.set_interfaces(surfaces);
        let b = db.build(module, &Default::default());
        (db, b)
    };
    let (mut db, b) = build_in(
        "critters",
        "pub type Critter = Entity with Stats
type Private = Entity with Stats

pub struct Pair {
    who: Critter
    n: int
}

pub component Stats {
    pub var health = 100

    pub fn hurt() {
        health -= 1
    }
}
",
        vec![],
    );
    assert!(!b.has_errors(), "{:#?}", b.diagnostics);
    let surface = db.interface("critters");
    assert!(
        surface
            .text
            .contains("pub type Critter = Entity with Stats\n"),
        "{}",
        surface.text
    );
    assert!(!surface.text.contains("Private"), "{}", surface.text);
    let (_, b) = build_in(
        "game",
        "component Trainer {
    fn weigh(p: Pair) -> int => p.n

    on use(user: Player) {
        if let foe: Critter = user.entity_within(8m) {
            foe.Stats.hurt()
            let n = weigh(Pair(who: foe, n: 2))
        }
    }
}
",
        vec![surface],
    );
    assert!(!b.has_errors(), "{:#?}", b.diagnostics);
}

/// A struct whose field names an alias, written before or after the alias.
const PAIR: &str = "struct Pair {
    who: Critter
    n: int
}
";
const PAIR_REST: &str = "type Critter = Entity with Stats

component Stats {
    pub var health = 100
}

component Keeper {
    var count = 0

    fn weigh(p: Pair) -> int => p.n + p.who.Stats.health

    on use(user: Player) {
        if let foe: Critter = user.entity_within(8m) {
            count += weigh(Pair(who: foe, n: 1))
        }
    }
}
";

#[test]
fn a_structs_field_may_name_an_alias() {
    // The struct before the alias and after it: an alias is known by name before any
    // struct's field is read [F12, F16].
    for src in [
        format!(
            "{PAIR}
{PAIR_REST}"
        ),
        format!(
            "{PAIR_REST}
{PAIR}"
        ),
    ] {
        let Some(o) = probe(&src) else { return };
        let e = seen(&o);
        assert!(
            e.is_empty(),
            "{e:#?}
{src}"
        );
    }
}

#[test]
fn a_struct_holding_an_alias_builds() {
    let Some(o) = probe(&format!(
        "{PAIR}
{PAIR_REST}"
    )) else {
        return;
    };
    o.clean();
    let weigh = o.pir("Keeper.weigh");
    assert!(weigh.contains("Stats"), "{weigh}");
}

#[test]
fn an_alias_may_name_a_struct_whose_field_names_another_alias() {
    // `Best` names a struct, `Score`, whose fields name `Points` and `Label`, aliases
    // declared after both; an enum's case may carry an alias too.
    let Some(o) = probe(
        "type Best = Score?

struct Score {
    points: Points
    label: Label
}

enum Call {
    scored(by: Best)
    none_left
}

type Points = int
type Label = string

component Board {
    var total = 0

    fn worth(c: Call) -> int {
        match c {
            .scored(by) => {
                if let s = by {
                    return s.points
                }
                return 0
            }
            .none_left => return 0
        }
    }

    on use(user: Player) {
        let best: Best = Score(points: 4, label: \"first\")
        if let s = best {
            total = s.points
        }
        total += worth(Call.scored(by: best))
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn an_alias_that_names_itself_through_a_struct_is_refused() {
    let Some(o) = probe(
        "type Chain = Link

struct Link {
    next: Chain?
    n: int
}

type Row = [Row]

type Pairs = [Nums]
type Nums = [int]

struct Grid {
    rows: Pairs
}

component Uses {
    var n = 0
}
",
    ) else {
        return;
    };
    let mut e = seen(&o);
    e.sort_by_key(|x| x.1);
    assert_eq!(
        e,
        [
            (
                "P0201",
                1,
                "Chain".to_string(),
                "`Chain` names itself, so it names no type".to_string()
            ),
            (
                "P0201",
                8,
                "Row".to_string(),
                "`Row` names itself, so it names no type".to_string()
            ),
            (
                "P0201",
                14,
                "Pairs".to_string(),
                "a struct's field can't be `Pairs` in this compiler: `Pairs` is `[Nums]`"
                    .to_string()
            ),
        ]
    );
}
