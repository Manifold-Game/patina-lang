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

component Stats {
    pub var element = Element.stone
    pub var health = 100

    pub fn damage(amount: int) {
        health -= amount
    }
}

component Mood {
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
fn an_engine_part_is_a_with_the_checker_takes() {
    // `Brain` is the engine's part a creature carries: `with Brain` checks. The
    // engine has no question that says whether an entity has one, so the build says
    // so in words rather than linking a test that can't be made.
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
    assert_eq!(e.len(), 1, "{e:#?}");
    assert_eq!(e[0].0, "P0990");
    assert!(
        e[0].3.ends_with(
            "this engine gives a mod no way to ask whether an entity has a `Brain`: `with Brain` isn't built against it"
        ),
        "{e:#?}"
    );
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
    on use(user: Player) {
        if let foe: Critter = user.entity_within(8m) {
            foe.Stats.hurt()
        }
    }
}
",
        vec![surface],
    );
    assert!(!b.has_errors(), "{:#?}", b.diagnostics);
}
