//! Rung 11's lowering, run by the interpreter: a block's properties are read and
//! set through the host by name [B2]; `random(in:)` and `random_offset` draw from
//! the world's seed at a place of their own [T4, B6]; a place's parts and steps are
//! worked out by the compiled code; a block that may be missing is no type
//! [B6]. The nightbloom's own code, with test keys.

mod support;

use crate::support::check_with;
use patina_interp::world::{PLAYER, World};
use patina_interp::{Trap, Val};
use patina_sema::Assets;
use patina_sema::blocks::{BlockDef, PropDef, PropKind};
use patina_syntax::TextRange;

const SRC: &str = "block Bloom {
    let grow_time = 8min
    let petal = @test:petal

    on every ~grow_time {
        if block.stage == 4 { spread(); return }
        if !world.clock.is_night { return }
        if !block.near(@test:water, within: 4) { return }
        block.stage += 1
    }

    on catch_up(missed: int, away: time) {
        block.stage = min(block.stage + missed div 2, 4)
    }

    on use(player: Player) {
        if block.stage < 4 { return }
        let petals = ItemStack.mint(petal, count: random(in: 2..4), reason: \"picked\")
        player.receive(petals)
        block.stage = 1
    }

    fn spread() {
        let spot = block.position + random_offset(within: 2)
        if !world.is_empty(spot) { return }
        if world.block_at(spot.below) != @test:grass { return }
        world.set_block(spot, to: @test:bloom) ?? return
    }

    pub fn lit_up() {
        block.lit = !block.lit
        if block.lit { block.stage = 0 }
    }

    pub fn empty_range() {
        block.stage = random(in: 4..2)
    }
}
";

fn assets() -> Assets {
    let mut a = Assets::parse("item test:petal\nblock test:grass\nblock test:water\n");
    let prop = |name: &str, kind: PropKind, default: &str| PropDef {
        name: name.into(),
        kind,
        default: default.into(),
        range: TextRange::default(),
    };
    a.add_block(BlockDef {
        key: "test:bloom".into(),
        file: "bloom.ron".into(),
        key_range: TextRange::default(),
        properties: vec![
            prop("stage", PropKind::Int { min: 0, max: 4 }, "0"),
            prop("lit", PropKind::Bool, "false"),
        ],
        add_at: None,
        has_properties: true,
        needs_comma: false,
        settings: Vec::new(),
        traits: vec!["manifold:usable".into()],
        states: Vec::new(),
        parts: Vec::new(),
    });
    a
}

fn compiled() -> patina_interp::front::Compiled {
    let checked = check_with(SRC, &assets());
    let errors: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    checked.compiled.expect("it lowers")
}

/// The host's answers: night, water near, the block at (10, 64, -3), the cell
/// it looks at empty, nothing loaded below it, and a mint of whatever count.
fn host(w: &mut World<'_>, night: bool) {
    w.m.host.hook = Some(Box::new(move |name, args, _| match name {
        "Clock.is_night" => Some(vec![Val::I32(i32::from(night))]),
        "ThisBlock.near" => Some(vec![Val::I32(1)]),
        "ThisBlock.position" => Some(vec![Val::I64(10), Val::I64(64), Val::I64(-3)]),
        "World.is_empty" => Some(vec![Val::I32(1)]),
        "World.block_at" => Some(vec![Val::I32(0), Val::I32(0), Val::I32(0)]),
        "ItemStack.mint" => Some(vec![Val::I32(1), Val::I32(0), Val::I32(0), args[2]]),
        _ => None,
    }));
}

/// What the code asked the host by `name`, each time, with its values.
fn asked<'w>(w: &'w World<'_>, name: &str) -> Vec<&'w [Val]> {
    w.m.host
        .log
        .iter()
        .filter(|e| e.name == format!("host:{name}"))
        .map(|e| e.args.as_slice())
        .collect()
}

fn stage(w: &World<'_>) -> i64 {
    w.m.host.cell.props.get("stage").copied().unwrap_or(0)
}

const TIMER: &str = "Bloom.every ~grow_time#run";

#[test]
fn a_bloom_grows_at_night() {
    let c = compiled();
    let mut w = World::new(&c);
    host(&mut w, true);
    w.m.host.cell.props.insert("stage".into(), 2);
    w.call(TIMER, &[]).unwrap();
    assert_eq!(stage(&w), 3);
    // The property is read and set by its name, through the host.
    let world_ops = w.logged("world:");
    assert!(
        world_ops
            .iter()
            .any(|e| e.contains("GetProp { name: \"stage\" }")),
        "{world_ops:?}"
    );
    assert!(
        world_ops
            .iter()
            .any(|e| e.contains("SetProp { name: \"stage\" }")),
        "{world_ops:?}"
    );
    // By day it stands still.
    let mut w = World::new(&c);
    host(&mut w, false);
    w.m.host.cell.props.insert("stage".into(), 2);
    w.call(TIMER, &[]).unwrap();
    assert_eq!(stage(&w), 2);
}

#[test]
fn a_grown_bloom_spreads_only_onto_grass() {
    let c = compiled();
    let mut w = World::new(&c);
    host(&mut w, true);
    w.m.host.cell.props.insert("stage".into(), 4);
    // The offset's three draws, each from -2 to 2.
    w.m.host.cell.draws.extend([1, 0, -2]);
    w.call(TIMER, &[]).unwrap();
    assert_eq!(stage(&w), 4);
    // It looked at the cell its position and the offset make, and below it,
    // where nothing is loaded: no grass, so no block is set.
    assert_eq!(
        asked(&w, "World.is_empty"),
        [&[Val::I64(11), Val::I64(64), Val::I64(-5)][..]]
    );
    assert_eq!(
        asked(&w, "World.block_at"),
        [&[Val::I64(11), Val::I64(63), Val::I64(-5)][..]]
    );
    assert!(asked(&w, "World.set_block").is_empty());
    // Three draws, each at a place of its own.
    let draws: Vec<String> = w
        .logged("world:")
        .into_iter()
        .filter(|e| e.contains("Random"))
        .collect();
    assert_eq!(draws.len(), 3, "{draws:?}");
    assert!(draws[0] != draws[1] && draws[1] != draws[2], "{draws:?}");
}

#[test]
fn picking_a_grown_bloom_mints_what_it_draws() {
    let c = compiled();
    let mut w = World::new(&c);
    host(&mut w, true);
    w.m.host.cell.props.insert("stage".into(), 4);
    w.m.host.cell.draws.push_back(3);
    w.call("Bloom.use", &PLAYER).unwrap();
    assert_eq!(stage(&w), 1);
    let mint = asked(&w, "ItemStack.mint");
    // The kind (a key), the count drawn, the reason: nothing goes before them.
    assert_eq!(mint.len(), 1);
    assert_eq!(mint[0][2], Val::I64(3), "{:?}", mint[0]);
    assert_eq!(asked(&w, "Player.receive").len(), 1);
    // Below stage 4 nothing is made.
    let mut w = World::new(&c);
    host(&mut w, true);
    w.m.host.cell.props.insert("stage".into(), 3);
    w.call("Bloom.use", &PLAYER).unwrap();
    assert_eq!(stage(&w), 3);
    assert!(w.logged("host:ItemStack.mint").is_empty());
}

#[test]
fn a_bloom_catches_up_half_the_runs_it_missed() {
    let c = compiled();
    for (from, missed, to) in [(1, 5, 3), (0, 0, 0), (2, 100, 4)] {
        let mut w = World::new(&c);
        host(&mut w, true);
        w.m.host.cell.props.insert("stage".into(), from);
        w.call("Bloom.catch_up", &[Val::I64(missed), Val::F64(60.0)])
            .unwrap();
        assert_eq!(stage(&w), to, "{from} + {missed} div 2");
    }
}

#[test]
fn a_bool_property_and_an_empty_range() {
    let c = compiled();
    let mut w = World::new(&c);
    host(&mut w, true);
    w.m.host.cell.props.insert("stage".into(), 3);
    w.call("Bloom.lit_up", &[]).unwrap();
    assert_eq!(w.m.host.cell.props.get("lit"), Some(&1));
    assert_eq!(stage(&w), 0);
    // A range whose end is below its start fails the run, in words.
    let mut w = World::new(&c);
    host(&mut w, true);
    match w.call("Bloom.empty_range", &[]) {
        Err(Trap::Fault { reason, .. }) => {
            assert!(reason.contains("whose end is below its start"), "{reason}")
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_grown_bloom_spreads_onto_grass() {
    let c = compiled();
    let mut w = World::new(&c);
    // The key the host gives back for the block below: grass.
    let key = b"test:grass";
    let at = w.m.host.heap;
    w.m.host.heap += 64;
    w.m.mem.write(at, key).unwrap();
    let len = key.len() as i32;
    w.m.host.hook = Some(Box::new(move |name, _, _| match name {
        "Clock.is_night" => Some(vec![Val::I32(1)]),
        "ThisBlock.position" => Some(vec![Val::I64(0), Val::I64(10), Val::I64(0)]),
        "World.is_empty" => Some(vec![Val::I32(1)]),
        "World.block_at" => Some(vec![Val::I32(1), Val::I32(at as i32), Val::I32(len)]),
        // `set_block` succeeds: its status is -1, and the refusal's text slot
        // (`.protected(reason)`) is empty.
        "World.set_block" => Some(vec![Val::I32(-1), Val::I32(0), Val::I32(0)]),
        _ => None,
    }));
    w.m.host.cell.props.insert("stage".into(), 4);
    w.m.host.cell.draws.extend([0, 0, 2]);
    w.call(TIMER, &[]).unwrap();
    let set = asked(&w, "World.set_block");
    assert_eq!(set.len(), 1, "{:?}", w.m.host.log);
    // The spot, then the type's key.
    assert_eq!(&set[0][..3], &[Val::I64(0), Val::I64(10), Val::I64(2)]);
    assert_eq!(w.text(set[0][3], set[0][4]), "test:bloom");
}

const BELT: &str = "pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => false
    event thawed()
}

block Belt: Freezable {
    fn freeze(duration: time) acts {
        block.frozen = true
        start thaw_in(duration)
    }

    fn is_frozen() -> bool => block.frozen

    fn thaw_in(duration: time) {
        wait duration
        block.frozen = false
        emit thawed()
    }
}
";

#[test]
fn a_belt_freezes_and_thaws_by_itself() {
    // The conveyor's code: its paused call and its event lower as a component's
    // do; who owns the call and what the event is raised on are the backend's
    // (E6, E8).
    let mut a = Assets::default();
    a.add_block(BlockDef {
        key: "test:belt".into(),
        file: "belt.ron".into(),
        key_range: TextRange::default(),
        properties: vec![PropDef {
            name: "frozen".into(),
            kind: PropKind::Bool,
            default: "false".into(),
            range: TextRange::default(),
        }],
        add_at: None,
        has_properties: true,
        needs_comma: false,
        settings: Vec::new(),
        traits: Vec::new(),
        states: Vec::new(),
        parts: Vec::new(),
    });
    let checked = check_with(BELT, &a);
    let errors: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let c = checked.compiled.unwrap();
    let mut w = World::new(&c);
    w.call("Belt.freeze", &[Val::F64(5.0)]).unwrap();
    assert_eq!(w.m.host.cell.props.get("frozen"), Some(&1));
    assert_eq!(w.call("Belt.is_frozen", &[]).unwrap(), [Val::I32(1)]);
    assert_eq!(w.tasks.len(), 1, "the thaw waits");
    w.advance(5 * 20).unwrap();
    w.run_due().unwrap();
    assert_eq!(w.m.host.cell.props.get("frozen"), Some(&0));
    assert_eq!(w.logged("emit:Belt.thawed").len(), 1);
}

#[test]
fn a_block_timer_is_worked_out_from_its_numbers_and_settings() {
    use patina_sema::items::{BlockTimer, Interval};
    let src = "block Bloom {
    let grow_time = 8min
    let quick = 2s

    on every ~grow_time { return }
    on every quick * 2 { return }
    on every 1min..grow_time { return }
    on every 4s, chance: 0.25 { return }
}
";
    let forms = |a: &Assets| -> Vec<BlockTimer> {
        let t = crate::support::typed(src, a);
        let errors: Vec<_> = t.diagnostics.iter().filter(|d| d.is_error()).collect();
        assert!(errors.is_empty(), "{errors:#?}");
        let bloom = t.components.iter().find(|c| c.name == "Bloom").unwrap();
        bloom
            .handlers
            .iter()
            .filter_map(|h| h.block_timer)
            .collect()
    };
    let s = |x: f64| Interval::Secs(x.to_bits());
    // `grow_time` is the block's first setting: the engine follows it, and is
    // told its value now where it can't.
    let grow = |now: f64| Interval::Setting {
        setting: 0,
        scale: 1f64.to_bits(),
        ticks: false,
        now: now.to_bits(),
    };
    assert_eq!(
        forms(&assets()),
        [
            BlockTimer::Memoryless(grow(480.0)),
            // `quick * 2`: the second setting, twice over.
            BlockTimer::Exact(Interval::Setting {
                setting: 1,
                scale: 2f64.to_bits(),
                ticks: false,
                now: 4f64.to_bits(),
            }),
            BlockTimer::Range(s(60.0), grow(480.0)),
            BlockTimer::Chance {
                step: s(4.0),
                chance: 0.25f64.to_bits()
            },
        ]
    );
    assert_eq!(
        forms(&assets())[0].fixed(),
        BlockTimer::Memoryless(s(480.0))
    );
    // The definition's value of a setting wins over the script's default.
    let mut a = assets();
    let mut def = a.blocks().next().unwrap().clone();
    def.settings.push(patina_sema::blocks::SettingValue {
        name: "grow_time".into(),
        value: "600.0".into(),
        name_range: TextRange::default(),
        value_range: TextRange::default(),
    });
    a.add_block(def);
    assert_eq!(forms(&a)[0], BlockTimer::Memoryless(grow(600.0)));
}
