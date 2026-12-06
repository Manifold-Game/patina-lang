//! The engine calls patina-1.0's criterion 2 waited on [reach]: `entity.remove_effect`
//! and `entity.stat` in server code; the client's `crosshair` (the engine's
//! `manifold:cursor_target_view`), read as the engine writes it and refused to
//! server code (P0859); and O8's worlds: `crypt.Waves?.f()`, a call only while the
//! world is open. Their runs on a server are the e2e's (`e2e/manifold/tests/reach.rs`).
//! Without an engine each test passes without building.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use review_backend_support::*;

const READ: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource";
const QUERY: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities";

/// The codes a mod of `files` is refused with, in order; `None` without an engine.
/// The corpus's catalog, and a stat.
fn refused(files: &[(&str, &str)]) -> Option<Vec<&'static str>> {
    let backend = backend()?;
    let mut known = patina_sema::Assets::parse(&format!(
        "{}
stat base:stat/speed
",
        read("examples/assets.txt")
    ));
    patina_manifold::assets::add_engine(
        &mut known,
        &engine()
            .map(|e| patina_host::read_engine_content(&e).unwrap())
            .unwrap_or_default(),
    );
    patina_manifold::assets::finish(&mut known);
    let b = build_with(&backend, files, known);
    for d in b.diagnostics.iter().filter(|d| d.is_error()) {
        eprintln!("{} {}", d.code, d.message);
    }
    Some(
        b.diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.code)
            .collect(),
    )
}

// ---- Server code: an effect ended, a stat read ----------------------------------------

const SERVER: &str = "component Curse {
    var seen = 0.0

    on every 1s {
        entity.remove_effect(@base:effect/slowness)
        if let speed = entity.stat(@base:stat/speed) {
            seen = speed
        }
        let fast = (entity.stat(of: @base:stat/speed) ?? 0.0) > 2.0
        if fast {
            entity.apply_effect(@base:effect/slowness, for: 3s)
        }
    }
}
";

#[test]
fn server_code_ends_an_effect_and_reads_a_stat() {
    let Some(codes) = refused(&[("curse.pta", SERVER)]) else {
        return;
    };
    assert_eq!(codes, Vec::<&str>::new());
}

/// A mod's own stats (`data/stats/`) are what `entity.stat(@…)` names, one asset
/// each, a file's list of them included.
#[test]
fn a_mods_own_stats_are_named_from_its_data() {
    let mut a = patina_sema::Assets::default();
    patina_manifold::assets::add_data_file(
        &mut a,
        "data/stats/health.ron",
        "[
    Stat(id: \"game:max_health\", base: 20.0, min: 1.0, max: 1000.0),
    Stat(id: \"game:health\", kind: Resource(max: \"game:max_health\",
         on_max_change: KeepFraction), base: 20.0, min: 0.0, max: 1000.0),
]
",
    );
    assert!(a.has("game:max_health", "stat"));
    assert!(a.has("game:health", "stat"));
}

// ---- The crosshair: client code's, never the server's ---------------------------------

const AIM: &str = "component Hook {
    sync var at: BlockPos? = none
}

client component Aim {
    needs hook: Hook

    on frame {
        if let b = crosshair.block {
            if let p = crosshair.place {
                let on_top = b.y + 1 == p.y
            }
        }
    }
}
";

#[test]
fn the_server_has_no_crosshair() {
    let src = "component Aim {
    var at: BlockPos? = none
    on every 1s {
        at = crosshair.block
    }
}
";
    let Some(codes) = refused(&[("aim.pta", src)]) else {
        return;
    };
    assert_eq!(codes, ["P0859"]);
}

/// `manifold:cursor_target_view` as the engine's `CursorTargetView`, encoded by the
/// engine's description of it: the block and the cell in front of its face.
fn target(backend: &Backend, hit: Option<([i32; 3], [i32; 3])>) -> Vec<u8> {
    let ints = |a: [i32; 3]| Value::list(a.iter().map(|n| Value::Int(i64::from(*n))));
    let hit = match hit {
        Some((block, place)) => Value::some(Value::record([
            ("block_pos", ints(block)),
            ("adjacent_pos", ints(place)),
        ])),
        None => Value::none(),
    };
    patina_host::value::encode_payload(
        &backend.bundle.schemas,
        "cursor-target",
        &Value::record([("hit", hit)]),
    )
    .expect("the engine's `cursor-target` encodes")
}

type Shown = Rc<RefCell<Option<Vec<u8>>>>;

/// A client's host with entity 4 in view and the crosshair resource as `now` holds.
fn client(h: &mut Scripted, id: u64, now: Shown) {
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        assert_eq!(args[1].i64() as u64, id, "only the crosshair is read");
        match &*now.borrow() {
            Some(bytes) => cx.list_at(rp, 1, 4, bytes),
            None => cx.u8(rp, 0),
        }
        Ok(vec![])
    });
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let p = cx.alloc(&4u64.to_le_bytes());
        cx.u32(rp, p);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
}

fn place(v: Option<[i32; 3]>) -> Vec<Val> {
    match v {
        Some(p) => vec![
            Val::I32(1),
            Val::I64(i64::from(p[0])),
            Val::I64(i64::from(p[1])),
            Val::I64(i64::from(p[2])),
        ],
        None => vec![Val::I32(0), Val::I64(0), Val::I64(0), Val::I64(0)],
    }
}

#[test]
fn client_code_reads_the_crosshair_as_the_engine_writes_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("aim.pta", AIM)]));
    let decls = declared(&backend, &linked);
    let id = backend.bundle.description.resources["cursor_target"].type_id;
    let systems: Vec<&Value> = items(at(&decls, "client"))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect();
    let reads: Vec<u64> = items(at(systems[0], "read_set")).iter().map(uint).collect();
    assert_eq!(reads, [id], "the frame reads the crosshair");

    let now: Shown = Rc::new(RefCell::new(None));
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    client(&mut h, id, Rc::clone(&now));
    let mut run = Run::new(&linked, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    let ask = |run: &mut Run<'_>, f: &str| {
        run.call(&format!("patina.client.crosshair.{f}"), &[])
            .unwrap_or_else(|e| panic!("crosshair.{f}: {e:?}"))
    };

    // Before the engine has a crosshair, and with nothing in reach: none, and the
    // run goes on.
    for bytes in [None, Some(target(&backend, None))] {
        *now.borrow_mut() = bytes;
        assert_eq!(ask(&mut run, "block"), place(None));
        assert_eq!(ask(&mut run, "place"), place(None));
    }
    // Places of one to five bytes each, of either sign.
    for (block, front) in [
        ([-3, 70, 1_000_000], [-3, 71, 1_000_000]),
        ([0, 0, 0], [0, 0, -1]),
        ([-64, 63, -65], [-65, 63, -65]),
        ([i32::MIN, i32::MAX, -8_192], [i32::MIN, i32::MAX, -8_191]),
    ] {
        *now.borrow_mut() = Some(target(&backend, Some((block, front))));
        assert_eq!(ask(&mut run, "block"), place(Some(block)), "{block:?}");
        assert_eq!(ask(&mut run, "place"), place(Some(front)), "{front:?}");
    }
    // A frame runs with the crosshair on a block's top.
    *now.borrow_mut() = Some(target(&backend, Some(([1, 2, 3], [1, 3, 3]))));
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
}

// ---- O8: another world's component, while it is open ----------------------------------

const WAVES: &str = "component Waves {
    var count = 0
    pub fn start() {
        count += 1
    }
}

component Gate {
    var home: WorldSpace? = none

    on every 1s {
        home = world.space
        if let crypt = home {
            crypt.Waves?.start()
        }
        world.space.Waves?.start()
        let r = realm
    }
}
";

#[test]
fn another_worlds_component_is_called_only_while_it_is_open() {
    let Some(codes) = refused(&[("gate.pta", WAVES)]) else {
        return;
    };
    assert_eq!(codes, Vec::<&str>::new());
}

#[test]
fn this_world_is_always_open_so_its_question_mark_is_refused() {
    let src = "component Waves {
    pub fn start() {}
}

component Gate {
    on every 1s {
        world.Waves?.start()
    }
}
";
    let Some(codes) = refused(&[("gate.pta", src)]) else {
        return;
    };
    assert_eq!(codes, ["P0327"]);
}

// ---- TIER-2 D6: a spawn's first values ------------------------------------------------

const BUG: &str = "enum Lane { left, right }

component Bug {
    let kind = \"plain\"
    var speed = 1.0
    sync var lane: Lane = .left
    var hits = 0
    var home: Vec3? = none
}
";

#[test]
fn a_spawn_gives_its_things_first_values() {
    for body in [
        "world.spawn(@game:goblin, at: entity.position, with: Bug(speed: 2.0))",
        "world.spawn(@game:goblin, at: entity.position, with: Bug(lane: .right, home: entity.position, speed: 0.5))",
        "world.spawn(@game:goblin, at: entity.position, with: Bug())",
        "let b = world.spawn(@game:brute, at: entity.position, with: Bug(hits: 3))\n        b.despawn()",
    ] {
        let nest = format!("component Nest {{\n    on every 5s {{\n        {body}\n    }}\n}}\n");
        let Some(codes) = refused(&[("bug.pta", BUG), ("nest.pta", &nest)]) else {
            return;
        };
        assert_eq!(codes, Vec::<&str>::new(), "`{body}`");
    }
}

#[test]
fn with_names_this_mods_component_and_its_vars() {
    for (body, want) in [
        // Not a component's values.
        ("with: 2.0", "P0332"),
        ("with: Lane.left", "P0332"),
        ("with: Nowhere(speed: 1.0)", "P0332"),
        // A setting, a var it doesn't have, a value with no name, one twice.
        ("with: Bug(kind: \"fast\")", "P0333"),
        ("with: Bug(sped: 2.0)", "P0333"),
        ("with: Bug(2.0)", "P0333"),
        ("with: Bug(speed: 1.0, speed: 2.0)", "P0333"),
    ] {
        let nest = format!(
            "component Nest {{\n    on every 5s {{\n        world.spawn(@game:goblin, at: entity.position, {body})\n    }}\n}}\n"
        );
        let Some(codes) = refused(&[("bug.pta", BUG), ("nest.pta", &nest)]) else {
            return;
        };
        assert_eq!(codes, [want], "`{body}`");
    }
    // A value of the wrong type is the var's type error.
    let nest = "component Nest {\n    on every 5s {\n        world.spawn(@game:goblin, at: entity.position, with: Bug(speed: \"fast\"))\n    }\n}\n";
    let Some(codes) = refused(&[("bug.pta", BUG), ("nest.pta", nest)]) else {
        return;
    };
    assert_eq!(codes.len(), 1, "{codes:?}");
    assert_ne!(codes, ["P0333"]);
}

// ---- The owner's decision 7: a spawn with several components' first values ------------

const GLOW: &str = "component Glow {
    var level = 1
    sync var lit = false
}
";

#[test]
fn a_spawn_gives_several_components_first_values() {
    for body in [
        "world.spawn(@game:goblin, at: entity.position, with: [Bug(speed: 2.0), Glow(level: 3)])",
        "world.spawn(@game:goblin, at: entity.position, with: [Glow(lit: true, level: 2), Bug()])",
        "world.spawn(@game:goblin, at: entity.position, with: [Bug(hits: 4)])",
        "let b = world.spawn(@game:brute, at: entity.position, with: [Bug(lane: .right), Glow()])
        b.despawn()",
        // The single form stays, beside the list's.
        "world.spawn(@game:goblin, at: entity.position, with: Glow(level: 5))
        world.spawn(@game:goblin, at: entity.position, with: [Glow(level: 5), Bug(speed: 0.5)])",
    ] {
        let nest = format!(
            "component Nest {{
    on every 5s {{
        {body}
    }}
}}
"
        );
        let Some(codes) = refused(&[("bug.pta", BUG), ("glow.pta", GLOW), ("nest.pta", &nest)])
        else {
            return;
        };
        assert_eq!(codes, Vec::<&str>::new(), "`{body}`");
    }
}

#[test]
fn a_list_of_components_names_each_once() {
    for (body, want) in [
        // No component at all.
        ("with: []", "P0332"),
        // An item that is no component's values.
        ("with: [Bug(speed: 1.0), 2.0]", "P0332"),
        ("with: [Bug(), Nowhere(speed: 1.0)]", "P0332"),
        // A component twice, and an item's own mistakes.
        ("with: [Bug(speed: 1.0), Glow(), Bug(hits: 2)]", "P0333"),
        ("with: [Glow(level: 1, level: 2), Bug()]", "P0333"),
        ("with: [Glow(dim: 1)]", "P0333"),
    ] {
        let nest = format!(
            "component Nest {{
    on every 5s {{
        world.spawn(@game:goblin, at: entity.position, {body})
    }}
}}
"
        );
        let Some(codes) = refused(&[("bug.pta", BUG), ("glow.pta", GLOW), ("nest.pta", &nest)])
        else {
            return;
        };
        assert_eq!(codes, [want], "`{body}`");
    }
}
