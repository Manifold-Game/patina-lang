//! Rung 9 (the tower defense), run: what the compiler makes of each new thing, as the
//! interpreter runs it against a scripted host.
//!
//! - `what_a_list_is_asked_runs`: `entity.nearby` without the entity itself, `first`
//!   and `last`, `max_by` and `min_by` (the earlier of two alike), `any`, `filter`, a
//!   loop over what `filter` kept, a range, `max` and `min`, and another entity's var
//!   read through the function made for it.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// The tower's entity: its handle and its lasting id.
const TOWER: (u64, u64) = (7, 700);

/// The engine's packed rows for `rows`: each (handle, lasting id, place).
fn rows(rows: &[(u64, u64, [f64; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    // One space, which every pose is in.
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for (handle, id, at) in rows {
        out.extend_from_slice(&handle.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
        // present: pose.
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        for c in at {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&0f32.to_le_bytes());
        out.extend_from_slice(&0f32.to_le_bytes());
    }
    out
}

/// Answer the host's one search (`entity.offering`) with `found`, each an entity's
/// handle and lasting id and the component it is found by, in the order the host
/// would give them (nearest first). Each search is noted: whether it named a
/// region.
fn finds(
    h: &mut Scripted,
    found: Vec<(u64, u64, u64)>,
    asked: std::rc::Rc<std::cell::RefCell<Vec<bool>>>,
) {
    h.on("manifold:entity/entity#offering", move |cx, args| {
        let (at, rp) = (args[0].i32() as u32, args[1].i32() as u32);
        // `which`, then `space`: some when the search is of a region.
        let region = cx.mem.read(at + 24, 1).unwrap()[0] == 1;
        asked.borrow_mut().push(region);
        let bytes: Vec<u8> = found
            .iter()
            .flat_map(|(handle, id, c)| [*handle, *id, *c])
            .flat_map(u64::to_le_bytes)
            .collect();
        // ok(list): where the rows are, and how many.
        cx.list_at(rp, 0, 4, &bytes);
        cx.u32(rp + 8, bytes.len() as u32 / 24);
        Ok(vec![])
    });
}

const WORLD: &str = "component Health {
    let max = 10
    sync var current = 10
    pub fn hurt(amount: int) {
        current -= amount
    }
}
component Enemy {
    needs health: Health
    sync var marks = 0
    pub fn mark(n: int) {
        marks += n
    }
}
";

#[test]
fn what_a_list_is_asked_runs() {
    let Some(backend) = backend() else { return };
    let tower = "component Tower {
    sync var count = 0
    sync var first = 0
    sync var last = 0
    sync var most = 0
    sync var least = 0
    sync var any_hurt = false
    sync var any_dead = false
    sync var kept = 0
    sync var sum = 0
    on use(by: Entity) {
        let foes = entity.nearby(Enemy, within: 12m)
        count = foes.count
        if let f = foes.first { first = f.Health.current }
        if let f = foes.last { last = f.Health.current }
        if let f = foes.max_by(foe => foe.Health.current) {
            most = f.Health.current
            f.Enemy.mark(1)
        }
        if let f = foes.min_by(foe => foe.Health.current) {
            least = f.Health.current
            f.Enemy.mark(10)
        }
        any_hurt = foes.any(foe => foe.Health.current < 5)
        any_dead = foes.any(foe => foe.Health.current == 0)
        let weak = foes.filter(foe => foe.Health.current <= 7)
        kept = weak.count
        for f in weak { sum += f.Health.current }
        for i in 1..3 { sum += i * 100 }
        sum += max(1, 2) * 1000 + min(1, 2) * 10000
    }
}
";
    let linked = linked(build(&backend, &[("w.pta", WORLD), ("t.pta", tower)]));
    let decls = declared(&backend, &linked);
    let host = |healths: &[(u64, i64)], with_self: bool| {
        let mut h = Scripted::new();
        h.server = true;
        fresh(&mut h, &decls, TOWER.0, false);
        // Each enemy, with what is left of it.
        for (handle, left) in healths {
            fresh(&mut h, &decls, *handle, false);
            h.parts.insert(
                (*handle, part("health--public")),
                Bytes::default().int(*left).done(),
            );
        }
        h.on("manifold:entity/entity#read-entities", |cx, args| {
            let rp = args[3].i32() as u32;
            cx.list_at(rp, 0, 4, &rows(&[(TOWER.0, TOWER.1, [0.0, 64.0, 0.0])]));
            Ok(vec![])
        });
        // Nearest first; the tower itself, when it is among them, nearest of all.
        let mut found: Vec<(u64, u64, u64)> = Vec::new();
        if with_self {
            found.push((TOWER.0, TOWER.1, part("enemy")));
        }
        found.extend(healths.iter().map(|(h, _)| (*h, *h * 100, part("enemy"))));
        let asked = Default::default();
        finds(&mut h, found, std::rc::Rc::clone(&asked));
        (h, asked)
    };
    let seen = |run: &mut Run<'_>| {
        run.host()
            .written(TOWER.0, part("tower--public"))
            .last()
            .map(|w| w.bytes.clone())
            .unwrap_or_default()
    };

    // Four enemies with 7, 3, 9 and 3 left, and the tower among what was found (as
    // if it carried `Enemy` too): it is not near itself.
    let (h, asked) = host(&[(21, 7), (22, 3), (23, 9), (24, 3)], true);
    let mut run = Run::new(&linked, h);
    run.dispatch("Tower", "use", TOWER, (5, 50)).unwrap();
    assert_eq!(*asked.borrow(), [true], "one search, of a region");
    assert_eq!(
        seen(&mut run),
        Bytes::default()
            .int(4) // count
            .int(7) // first
            .int(3) // last
            .int(9) // most
            .int(3) // least
            .byte(1) // any hurt
            .byte(0) // any dead
            .int(3) // kept: 7, 3, 3
            .int(7 + 3 + 3 + 600 + 2000 + 10_000)
            .done()
    );
    let marks = |run: &mut Run<'_>, handle: u64| {
        run.host()
            .written(handle, part("enemy--public"))
            .last()
            .map(|w| w.bytes.clone())
    };
    assert_eq!(
        marks(&mut run, 23),
        Some(Bytes::default().int(1).done()),
        "the strongest"
    );
    assert_eq!(
        marks(&mut run, 22),
        Some(Bytes::default().int(10).done()),
        "the weakest: the earlier of the two with 3 left"
    );
    assert_eq!(marks(&mut run, 24), None);
    assert_eq!(marks(&mut run, 21), None);

    // Nothing near: every `?` is none, nothing is any, nothing is kept, and the
    // range and the two picks still count.
    let (h, _) = host(&[], false);
    let mut run = Run::new(&linked, h);
    run.dispatch("Tower", "use", TOWER, (5, 50)).unwrap();
    assert_eq!(
        seen(&mut run),
        Bytes::default()
            .int(0)
            .int(0)
            .int(0)
            .int(0)
            .int(0)
            .byte(0)
            .byte(0)
            .int(0)
            .int(600 + 2000 + 10_000)
            .done()
    );

    // One enemy, and no tower among what was found: it is first and last, most and
    // least.
    let (h, _) = host(&[(21, 0)], false);
    let mut run = Run::new(&linked, h);
    run.dispatch("Tower", "use", TOWER, (5, 50)).unwrap();
    assert_eq!(
        seen(&mut run),
        Bytes::default()
            .int(1)
            .int(0)
            .int(0)
            .int(0)
            .int(0)
            .byte(1)
            .byte(1)
            .int(1)
            .int(600 + 2000 + 10_000)
            .done()
    );
    assert_eq!(marks(&mut run, 21), Some(Bytes::default().int(11).done()));
}

/// A range's ends, each way they can stand: one pass, none, and the two ends of the
/// ints, which overflow nothing.
#[test]
fn a_range_runs() {
    let Some(backend) = backend() else { return };
    let counter = "component Counter {
    let from = 1
    let to = 3
    sync var passes = 0
    sync var sum = 0
    sync var last = 0
    on use(by: Entity) {
        for i in from..to {
            passes += 1
            sum += i
            last = i
        }
        for j in to..to { passes += 100 }
        for k in to..from { passes += 1000 }
        for a in 1..2 {
            for b in a..2 { sum += 10 }
        }
    }
}
";
    let linked = linked(build(&backend, &[("c.pta", counter)]));
    let decls = declared(&backend, &linked);
    let run_with = |from: i64, to: i64| {
        let mut h = Scripted::new();
        h.server = true;
        fresh(&mut h, &decls, TOWER.0, false);
        h.parts.insert(
            (TOWER.0, part("counter--settings")),
            Bytes::default().int(from).int(to).done(),
        );
        let mut run = Run::new(&linked, h);
        run.dispatch("Counter", "use", TOWER, (5, 50)).unwrap();
        run.host()
            .written(TOWER.0, part("counter--public"))
            .last()
            .map(|w| w.bytes.clone())
            .unwrap_or_default()
    };
    // 1..3: three passes, then one of `to..to`, none of `to..from`, and three of the
    // nested pair.
    assert_eq!(
        run_with(1, 3),
        Bytes::default().int(103).int(6 + 30).int(3).done()
    );
    // The last int is counted to and not past, and the first is counted from.
    let edge = "component Edge {
    let from = 1
    let to = 3
    sync var passes = 0
    sync var last = 0
    on use(by: Entity) {
        for i in from..to {
            passes += 1
            last = i
        }
    }
}
";
    let edges = review_backend_support::linked(build(&backend, &[("e.pta", edge)]));
    let decls = declared(&backend, &edges);
    for (from, to) in [(i64::MAX - 1, i64::MAX), (i64::MIN, i64::MIN + 1)] {
        let mut h = Scripted::new();
        h.server = true;
        fresh(&mut h, &decls, TOWER.0, false);
        h.parts.insert(
            (TOWER.0, part("edge--settings")),
            Bytes::default().int(from).int(to).done(),
        );
        let mut run = Run::new(&edges, h);
        run.dispatch("Edge", "use", TOWER, (5, 50)).unwrap();
        assert_eq!(
            run.host()
                .written(TOWER.0, part("edge--public"))
                .last()
                .unwrap()
                .bytes,
            Bytes::default().int(2).int(to).done(),
            "{from}..{to}"
        );
    }
}

/// A key that is a float picks as one that is an int does, and `any` stops asking
/// at the first item that answers yes: the items after it are never read.
#[test]
fn a_float_key_and_an_early_exit() {
    let Some(backend) = backend() else { return };
    let world = "component Enemy {
    sync var speed = 1.5
    sync var marks = 0
    pub fn mark(n: int) {
        marks += n
    }
}
";
    let tower = "component Tower {
    sync var fastest = 0.0
    sync var slowest = 0.0
    sync var quick = false
    on use(by: Entity) {
        let foes = entity.nearby(Enemy, within: 12m)
        if let f = foes.max_by(foe => foe.Enemy.speed) {
            fastest = f.Enemy.speed
            f.Enemy.mark(1)
        }
        if let f = foes.min_by(foe => foe.Enemy.speed) {
            slowest = f.Enemy.speed
            f.Enemy.mark(10)
        }
    }
    on touch(by: Entity) {
        quick = entity.nearby(Enemy, within: 12m).any(foe => foe.Enemy.speed > 2.0)
    }
}
";
    let linked = linked(build(&backend, &[("w.pta", world), ("t.pta", tower)]));
    let decls = declared(&backend, &linked);
    let host = |speeds: &[(u64, f64)]| {
        let mut h = Scripted::new();
        h.server = true;
        fresh(&mut h, &decls, TOWER.0, false);
        for (handle, speed) in speeds {
            fresh(&mut h, &decls, *handle, false);
            h.parts.insert(
                (*handle, part("enemy--public")),
                Bytes::default().float(*speed).int(0).done(),
            );
        }
        h.on("manifold:entity/entity#read-entities", |cx, args| {
            let rp = args[3].i32() as u32;
            cx.list_at(rp, 0, 4, &rows(&[(TOWER.0, TOWER.1, [0.0, 64.0, 0.0])]));
            Ok(vec![])
        });
        let found = speeds
            .iter()
            .map(|(h, _)| (*h, *h * 100, part("enemy")))
            .collect();
        finds(&mut h, found, Default::default());
        h
    };
    let speeds = [(21, 1.5), (22, 2.5), (23, 0.25), (24, 2.5), (25, 0.25)];

    // The fastest and the slowest, each the earlier of two alike.
    let mut run = Run::new(&linked, host(&speeds));
    run.dispatch("Tower", "use", TOWER, (5, 50)).unwrap();
    assert_eq!(
        run.host()
            .written(TOWER.0, part("tower--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().float(2.5).float(0.25).byte(0).done()
    );
    let marks = |run: &mut Run<'_>, handle: u64, speed: f64, marks: i64| {
        assert_eq!(
            run.host()
                .written(handle, part("enemy--public"))
                .last()
                .map(|w| w.bytes.clone()),
            (marks != 0).then(|| Bytes::default().float(speed).int(marks).done()),
            "entity {handle}"
        );
    };
    marks(&mut run, 22, 2.5, 1);
    marks(&mut run, 24, 2.5, 0);
    marks(&mut run, 23, 0.25, 10);
    marks(&mut run, 25, 0.25, 0);

    // `any`: the second is quick, so the closure stops there; the speeds it reads
    // are read for all five at once before it (the bulk read, lists-seams S7:
    // one host call for the list instead of one an item, specs/s7-measure.md).
    let mut run = Run::new(&linked, host(&speeds));
    run.dispatch("Tower", "touch", TOWER, (5, 50)).unwrap();
    assert_eq!(
        run.host()
            .written(TOWER.0, part("tower--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().float(0.0).float(0.0).byte(1).done()
    );
    let one_by_one: Vec<u64> = run
        .host()
        .log
        .iter()
        .filter(|a| a.name.ends_with("read-entity-component"))
        .filter(|a| a.args[2].i64() as u64 == part("enemy--public"))
        .map(|a| a.args[1].i64() as u64)
        .collect();
    assert_eq!(one_by_one, Vec::<u64>::new(), "no read an item");
    let bulk = run
        .host()
        .log
        .iter()
        .filter(|a| a.name.ends_with("read-entity-components"))
        .filter(|a| a.args[1].i64() as u64 == part("enemy--public"))
        .count();
    assert_eq!(bulk, 1, "one read for the list");
}

/// An entity in a var [T6]. The part holds the engine's reference (a handle and a
/// lasting id); the handle is of the run that wrote it, so each time the part is
/// read the entity is found again by its id. One that is gone reads as `none`. One
/// spawned in this tick, which is not in the world yet, reads back as it was put.
#[test]
fn an_entity_in_a_var_is_found_again() {
    let Some(backend) = backend() else { return };
    let tower = "component Tower {
    var target: Entity? = none
    sync var seen = 0
    on use(by: Entity) {
        target = by
    }
    on touch(by: Entity) {
        if let t: Entity with Enemy = target {
            seen += 1
            t.Enemy.mark(1)
        } else {
            seen -= 1
        }
    }
}
";
    let linked = linked(build(&backend, &[("w.pta", WORLD), ("t.pta", tower)]));
    let decls = declared(&backend, &linked);
    // The declared kind: an optional reference.
    let schema = schema_of(&decls, "tower");
    let kind = format!("{:?}", schema[0].1);
    assert!(
        kind.contains("Option") && kind.contains("EntityRef"),
        "{schema:?}"
    );
    // What `resolve-id` answers for the lasting id 2100, and the tick it is.
    let host = |found: Option<u64>, tick: i64, kept: Option<Vec<u8>>| {
        let mut h = Scripted::new();
        h.server = true;
        fresh(&mut h, &decls, TOWER.0, false);
        for enemy in [21, 99] {
            fresh(&mut h, &decls, enemy, false);
        }
        if let Some(bytes) = kept {
            h.parts.insert((TOWER.0, part("tower")), bytes);
        }
        h.on("manifold:entity/entity#resolve-id", move |cx, args| {
            assert_eq!(args[0].i64(), 2100);
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, u8::from(found.is_some()));
            cx.u64(rp + 16, found.unwrap_or(0));
            Ok(vec![])
        });
        h.on("manifold:world/world-time#tick", move |_, _| {
            Ok(vec![patina_interp::Val::I64(tick)])
        });
        h
    };
    let plain = |bytes: &mut Vec<u8>, n: u64| varint(n, bytes);
    let kept = |handle: u64| {
        let mut b = vec![1u8];
        plain(&mut b, handle);
        plain(&mut b, 2100);
        b
    };
    let tower_part = |run: &mut Run<'_>| {
        run.host()
            .written(TOWER.0, part("tower"))
            .last()
            .map(|w| w.bytes.clone())
    };
    let seen = |run: &mut Run<'_>| {
        run.host()
            .written(TOWER.0, part("tower--public"))
            .last()
            .map(|w| w.bytes.clone())
    };
    let marked = |run: &mut Run<'_>, enemy: u64| {
        !run.host().written(enemy, part("enemy--public")).is_empty()
    };

    // Kept: the handle it had and its lasting id.
    let mut run = Run::new(&linked, host(Some(21), 5, None));
    run.dispatch("Tower", "use", TOWER, (21, 2100)).unwrap();
    assert_eq!(tower_part(&mut run), Some(kept(21)));

    // Read in a later session, where the same entity has handle 99: found, and
    // what is asked of it goes to 99.
    let mut run = Run::new(&linked, host(Some(99), 900, Some(kept(21))));
    run.dispatch("Tower", "touch", TOWER, (5, 50)).unwrap();
    assert_eq!(seen(&mut run), Some(Bytes::default().int(1).done()));
    assert!(marked(&mut run, 99) && !marked(&mut run, 21));

    // Gone: the var reads `none`.
    let mut run = Run::new(&linked, host(None, 900, Some(kept(21))));
    run.dispatch("Tower", "touch", TOWER, (5, 50)).unwrap();
    assert_eq!(seen(&mut run), Some(Bytes::default().int(-1).done()));

    // Spawned in this run (no handle yet): written with the mark of the tick,
    // -2 - tick. Read in the same tick it is there, with no handle still; read in
    // a later one, when the engine still does not know it, it is `none`.
    let mut run = Run::new(&linked, host(None, 7, None));
    run.dispatch("Tower", "use", TOWER, (0, 2100)).unwrap();
    let pending = kept((-2i64 - 7) as u64);
    assert_eq!(tower_part(&mut run), Some(pending.clone()));
    let mut run = Run::new(&linked, host(None, 8, Some(pending.clone())));
    run.dispatch("Tower", "touch", TOWER, (5, 50)).unwrap();
    assert_eq!(seen(&mut run), Some(Bytes::default().int(-1).done()));
    let mut run = Run::new(&linked, host(Some(99), 8, Some(pending)));
    run.dispatch("Tower", "touch", TOWER, (5, 50)).unwrap();
    assert_eq!(seen(&mut run), Some(Bytes::default().int(1).done()));
}

/// `let goblin: Prefab with Enemy` tells the engine what the prefab must carry, by
/// the component's key, so the engine holds a prefab chosen for it to that. A
/// prefab setting that asks for nothing names nothing.
#[test]
fn a_prefab_setting_says_what_it_carries() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "waves.pta",
            "component Enemy {
    sync var marks = 0
}
component Waves {
    let goblin: Prefab with Enemy = @game:goblin
    let anything: Prefab = @game:brute
    sync var n = 0
}
",
        )],
    );
    let decls = format!("{:?}", declared(&backend, &linked(b)));
    assert!(
        decls.contains("game:enemy"),
        "the requirement is declared by the component's key"
    );
    // Once: for `goblin`, not for `anything`. (The key is also the component's own
    // declaration; the requirement adds one.)
    let named = decls.matches("\"game:enemy\"").count();
    let b = build(
        &backend,
        &[(
            "waves.pta",
            "component Enemy {
    sync var marks = 0
}
component Waves {
    let goblin: Prefab = @game:goblin
    let anything: Prefab = @game:brute
    sync var n = 0
}
",
        )],
    );
    let plain = format!("{:?}", declared(&backend, &linked(b)));
    assert!(
        named > plain.matches("\"game:enemy\"").count(),
        "`with Enemy` names the component where a plain `Prefab` does not"
    );
}

/// `world.spawn(kind, at:, owner: player)` names the player in the spawn [T1]: the
/// op carries `Some(Owner::Player(id))`, the id's sixteen bytes as the engine has
/// them. A spawn with no owner written is the op it always was, and a mod that
/// names no owner has no code for one.
#[test]
fn a_spawn_names_its_owner() {
    let Some(backend) = backend() else { return };
    let script = |owner: &str| {
        format!(
            "component Builder {{
    let kind: Prefab = @game:goblin
    sync var built = 0
    on use(by: Player) {{
        let made = world.spawn(kind, at: entity.position{owner})
        built += 1
    }}
}}
"
        )
    };
    let functions = |text: &str| -> Vec<String> {
        let b = build(&backend, &[("builder.pta", text)]);
        review_backend_support::linked(b)
            .pir
            .functions
            .iter()
            .map(|f| f.name.clone())
            .collect()
    };
    let plain = functions(&script(""));
    let none = functions(&script(", owner: none"));
    let owned = functions(&script(", owner: by"));
    let has = |fs: &[String], name: &str| fs.iter().any(|f| f == name);
    assert!(has(&plain, "patina.host.spawn") && !has(&plain, "patina.host.spawn.owned"));
    assert_eq!(none, plain, "`owner: none` is no owner written");
    assert!(has(&owned, "patina.host.spawn.owned") && !has(&owned, "patina.host.spawn"));
}

/// `entity.owner` reads the engine's owner of an entity from its row, and only a mod
/// that reads it has the code that asks.
#[test]
fn an_owner_is_read_only_where_it_is_asked() {
    let Some(backend) = backend() else { return };
    let script = |line: &str| {
        format!(
            "component Purse {{
    sync var coins = 0
    pub fn add(n: int) {{
        coins += n
    }}
}}
component Toll {{
    sync var taken = 0
    on use(by: Entity) {{
        {line}
        taken += 1
    }}
}}
"
        )
    };
    let functions = |text: &str| -> Vec<String> {
        let b = build(&backend, &[("toll.pta", text)]);
        review_backend_support::linked(b)
            .pir
            .functions
            .iter()
            .map(|f| f.name.clone())
            .collect()
    };
    let asks = functions(&script("by.owner?.Purse?.add(1)"));
    let does_not = functions(&script("taken += 0"));
    let has = |fs: &[String], name: &str| fs.iter().any(|f| f == name);
    assert!(has(&asks, "patina.host.entity.owner"), "{asks:#?}");
    assert!(has(&asks, "patina.task.player_again"), "{asks:#?}");
    assert!(!has(&does_not, "patina.host.entity.owner"));
    assert!(!has(&does_not, "patina.task.player_again"));
}
