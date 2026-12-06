//! Rung 11, stage 5: `random(in:)`, `ItemStack.mint`, a stack's `burn` and
//! `player.receive` link onto the engine's functions (`world-time.random`,
//! `amounts.mint-stack`, `amounts.burn`, `amounts.receive`), each only where it is
//! used [T4, B7]; a block's properties and `near` run against a scripted engine
//! (`block-values`, `world-edit.count-near`) [B2, B6]. Against Manifold's real host
//! bundle; without an engine it fails (`review_driver_support/engine.rs`).

use patina_manifold::ManifoldLinked;

use patina_db::Db;
use patina_sema::Assets;

#[path = "review_driver_support/engine.rs"]
mod engine;

/// The engine functions a mod's module imports, as `module#name`.
fn imports(src: &str) -> Vec<String> {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    db.set_assets(Assets::parse("item test:petal\n"));
    db.set_file("scripts/l.pta", src.to_string());
    db.set_uses(vec!["item.give".into()]);
    let built = db.build("m", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = built.linked.expect("it links");
    linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect()
}

#[test]
fn a_draw_a_mint_and_a_burn_link_onto_the_engine() {
    let got = imports(
        "component Lottery {
    var won = 0

    on use(player: Player) {
        won = random(in: 1..6)
        let prize = ItemStack.mint(@test:petal, count: won, reason: \"lottery\")
        prize.burn(\"no one wanted it\")
    }
}
",
    );
    for want in ["#random", "#mint-stack", "#burn"] {
        assert!(got.iter().any(|i| i.ends_with(want)), "{want} in {got:#?}");
    }
    assert!(
        got.iter()
            .any(|i| i.contains("world-time") && i.ends_with("#random")),
        "{got:#?}"
    );
}

#[test]
fn a_mod_that_draws_and_mints_nothing_asks_nothing_new() {
    let got = imports(
        "component Counter {
    var clicks = 0

    on use(player: Player) {
        clicks += 1
    }
}
",
    );
    for not in [
        "#random",
        "#mint-stack",
        "#burn",
        "#receive",
        "#count-near",
        "#prop-slot",
        "#with-prop",
        "#set-block",
    ] {
        assert!(!got.iter().any(|i| i.ends_with(not)), "{not} in {got:#?}");
    }
}

#[test]
fn a_gift_goes_by_the_delivery_rule() {
    let got = imports(
        "component Gift {
    on use(player: Player) {
        player.receive(ItemStack.mint(@test:petal, count: 2, reason: \"gift\"))
    }
}
",
    );
    assert!(
        got.iter()
            .any(|i| i.contains("item/amounts") && i.ends_with("#receive")),
        "{got:#?}"
    );
    // Not placed by hand: the engine's rule decides where the items go.
    assert!(!got.iter().any(|i| i.ends_with("#place")), "{got:#?}");
}

// ---- A block's glue, run against a scripted engine ----------------------------------
//
// These lower a block's instructions with the real host's WIT and run them in the
// interpreter, the cell record laid out as the block handler system and a block's
// call lay it (`patina_manifold::blocks`). The engine's
// block values here: the bloom is type 7, and a value is 1000 + 2 × stage's index
// + lit; `stage` runs from 1 to 5, slot 3; `lit` is a bool, slot 4. Water is type
// 21, grass 22, and only water is near the cell.

use patina_interp::scripted::{Cx, Scripted};
use patina_interp::{Machine, Trap, Val};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Inst, Module, Operand, ValTy, WorldInst};
use patina_manifold::bindings::Lowering;
use patina_manifold::blocks::{
    CELL_SIZE, CELL_SPACE_HIGH, CELL_SPACE_LOW, CELL_TYPE, CELL_VALUE, CELL_X, CELL_Y, CELL_Z,
};

/// Where the test lays the run's cell record: above the guest's heap, below the
/// scripted host's own memory.
const CELL: u32 = 2 << 20;
const BLOOM: u32 = 7;
const WATER: u32 = 21;

/// How these tests assemble: as Manifold's backend does, with the producer `test`.
const TEST_ASSEMBLY: patina_wasm::AssembleOptions<'static> = patina_wasm::AssembleOptions {
    producer: "test",
    debug_section: patina_manifold::DEBUG_SECTION,
};

/// The module: test functions over a block's instructions, lowered onto the host.
fn block_module() -> (Module, patina_ir::GlobalId) {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let binding = |want: fn(&Lowering) -> bool| {
        *backend
            .resolved
            .lowerings
            .iter()
            .find(|(_, l)| want(l))
            .expect("the prelude binds it")
            .0
    };
    let near = binding(|l| matches!(l, Lowering::BlockNear));
    let receive = binding(|l| matches!(l, Lowering::PlayerReceive));
    let mut m = Module::new();
    m.functions.extend(patina_ir::runtime::functions());
    let bundle = m.global(0);
    let world = |op: WorldInst, args: Vec<Operand>, results| Inst::World { op, args, results };
    let stage = || WorldInst::GetProp {
        name: "stage".into(),
    };
    let set_stage = || WorldInst::SetProp {
        name: "stage".into(),
    };

    let mut b = FnBuilder::new("t.stage", vec![], vec![ValTy::I64]);
    let s = b.local(ValTy::I64);
    b.emit(world(stage(), vec![], vec![s]));
    b.ret(vec![l(s)]);
    m.functions.push(b.finish());

    let mut b = FnBuilder::new("t.grow", vec![], vec![]);
    let s = b.local(ValTy::I64);
    b.emit(world(stage(), vec![], vec![s]));
    let next = b.bin64(BinOp::Add, l(s), i64c(1));
    b.emit(world(set_stage(), vec![l(next)], vec![]));
    b.ret(vec![]);
    m.functions.push(b.finish());

    let mut b = FnBuilder::new("t.set_stage", vec![ValTy::I64], vec![]);
    let v = b.param(0);
    b.emit(world(set_stage(), vec![l(v)], vec![]));
    b.ret(vec![]);
    m.functions.push(b.finish());

    let mut b = FnBuilder::new("t.lit", vec![], vec![ValTy::I32]);
    let x = b.local(ValTy::I32);
    b.emit(world(
        WorldInst::GetProp { name: "lit".into() },
        vec![],
        vec![x],
    ));
    b.ret(vec![l(x)]);
    m.functions.push(b.finish());

    let mut b = FnBuilder::new("t.light", vec![], vec![]);
    b.emit(world(
        WorldInst::SetProp { name: "lit".into() },
        vec![i32c(1)],
        vec![],
    ));
    b.ret(vec![]);
    m.functions.push(b.finish());

    for (name, key) in [("t.near_water", "m:water"), ("t.near_grass", "m:grass")] {
        let key_at = m.data(key.as_bytes().to_vec());
        let mut b = FnBuilder::new(name, vec![ValTy::I64], vec![ValTy::I32]);
        let found = b.local(ValTy::I32);
        b.emit(Inst::HostCall {
            binding: near,
            args: vec![Operand::Data(key_at), i32c(key.len() as i32), l(b.param(0))],
            results: vec![found],
        });
        b.ret(vec![l(found)]);
        m.functions.push(b.finish());
    }

    let mut params = vec![ValTy::I64; 5];
    params.extend([ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64]);
    let mut b = FnBuilder::new("t.give", params, vec![]);
    let args = (0..9).map(|i| l(b.param(i))).collect();
    b.emit(Inst::HostCall {
        binding: receive,
        args,
        results: vec![],
    });
    b.ret(vec![]);
    m.functions.push(b.finish());

    let glue = patina_manifold::glue::Glue::new(
        &backend.bundle,
        &backend.resolve,
        &backend.resolved,
        "m",
        bundle,
        Vec::new(),
    );
    glue.lower_host(&mut m).expect("it lowers onto the host");
    let cell = (*glue.cell.borrow()).expect("a block's code has a cell");
    let refused = patina_manifold::glue_ext::fail_refused_fn(&mut m);
    m.functions.push(refused);
    m.functions
        .push(patina_manifold::glue_ext::fail_joined_fn());
    patina_wasm::assemble(&m, &TEST_ASSEMBLY).expect("it assembles into a valid module");
    (m, cell)
}

fn word(cx: &Cx<'_>, at: u32) -> u32 {
    u32::from_le_bytes(cx.mem.read(at, 4).unwrap().try_into().unwrap())
}

/// The engine's block values, block search and delivery, as the WIT lays out
/// their answers.
fn engine_host() -> Scripted {
    let mut h = Scripted::new();
    // `result<prop-info, value-error>`: the slot at 4, the kind's case at 8, an
    // int's range at 12 and 16, the default at 20.
    h.on("manifold:world/block-values#prop-slot", |cx, args| {
        let rp = args[3].i32() as u32;
        match (args[0].i32() as u32, cx.text(args[1], args[2]).as_str()) {
            (BLOOM, "stage") => {
                cx.u8(rp, 0);
                cx.u32(rp + 4, 3);
                cx.u8(rp + 8, 0);
                cx.u32(rp + 12, 1);
                cx.u32(rp + 16, 5);
            }
            (BLOOM, "lit") => {
                cx.u8(rp, 0);
                cx.u32(rp + 4, 4);
                cx.u8(rp + 8, 1);
            }
            // `unknown-prop`.
            _ => {
                cx.u8(rp, 1);
                cx.u8(rp + 4, 2);
            }
        }
        Ok(vec![])
    });
    h.on("manifold:world/block-values#prop", |cx, args| {
        let (value, slot, rp) = (args[0].i32() as u32, args[1].i32(), args[2].i32() as u32);
        let i = if slot == 3 {
            (value - 1000) / 2
        } else {
            (value - 1000) % 2
        };
        cx.u8(rp, 0);
        cx.u32(rp + 4, i);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#with-prop", |cx, args| {
        let (value, slot, index) = (args[0].i32() as u32, args[1].i32(), args[2].i32() as u32);
        let rp = args[3].i32() as u32;
        let (stage, lit) = ((value - 1000) / 2, (value - 1000) % 2);
        let new = match slot {
            3 if index <= 4 => Some(1000 + 2 * index + lit),
            4 => Some(1000 + 2 * stage + index),
            _ => None,
        };
        match new {
            Some(v) => {
                cx.u8(rp, 0);
                cx.u32(rp + 4, v);
            }
            // `out-of-range`.
            None => {
                cx.u8(rp, 1);
                cx.u8(rp + 4, 4);
            }
        }
        Ok(vec![])
    });
    h.on("manifold:world/world-edit#set-block", |cx, args| {
        cx.u8(args[10].i32() as u32, 0);
        Ok(vec![])
    });
    // `result<option<u32>, query-error>`: whether there is one at 4, the id at 8.
    h.on("manifold:entity/entity#asset-id", |cx, args| {
        let rp = args[4].i32() as u32;
        cx.u8(rp, 0);
        let id = match cx.text(args[2], args[3]).as_str() {
            "m:water" => Some(WATER),
            "m:grass" => Some(22),
            _ => None,
        };
        cx.u8(rp + 4, u8::from(id.is_some()));
        cx.u32(rp + 8, id.unwrap_or(0));
        Ok(vec![])
    });
    // `result<near-count, edit-error>`: found at 4.
    h.on("manifold:world/world-edit#count-near", |cx, args| {
        let ty = word(cx, args[7].i32() as u32);
        let rp = args[10].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, u32::from(ty == WATER));
        cx.u32(rp + 8, 0);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#receive", |cx, args| {
        cx.u8(args[3].i32() as u32, 0);
        Ok(vec![])
    });
    h
}

/// A machine over the module, its run's cell a bloom at stage 3, unlit.
fn bloom_run(m: &Module, cell: patina_ir::GlobalId) -> Machine<'_, Scripted> {
    let mut run = Machine::new(m, engine_host());
    run.globals[cell.0 as usize] = CELL as i32;
    run.mem.ensure(CELL + 64);
    let mut record = vec![0u8; CELL_SIZE as usize];
    record[CELL_SPACE_HIGH as usize..][..8].copy_from_slice(&0x1111u64.to_le_bytes());
    record[CELL_SPACE_LOW as usize..][..8].copy_from_slice(&0x2222u64.to_le_bytes());
    for (at, v) in [(CELL_X, 5i32), (CELL_Y, 64), (CELL_Z, -3)] {
        record[at as usize..][..4].copy_from_slice(&v.to_le_bytes());
    }
    record[CELL_VALUE as usize..][..4].copy_from_slice(&1004u32.to_le_bytes());
    record[CELL_TYPE as usize..][..4].copy_from_slice(&BLOOM.to_le_bytes());
    run.mem.write(CELL, &record).unwrap();
    run
}

fn asked(run: &Machine<'_, Scripted>, name: &str) -> Vec<Vec<Val>> {
    let name = format!("#{name}");
    run.host
        .log
        .iter()
        .filter(|a| a.name.ends_with(&name))
        .map(|a| a.args.clone())
        .collect()
}

fn failed(run: &Machine<'_, Scripted>, out: Result<Vec<Val>, Trap>) -> String {
    assert!(out.is_err(), "the run should fail");
    run.host.failing.join(" / ")
}

#[test]
fn a_property_is_read_and_set_through_its_slot() {
    let (m, cell) = block_module();
    let mut run = bloom_run(&m, cell);
    // A whole number is its index plus the lowest value.
    assert_eq!(run.call("t.stage", &[]).unwrap(), [Val::I64(3)]);
    // A write: the value with the property changed, set as the mod, in the cell's
    // world and place; the run then reads what it wrote.
    run.call("t.grow", &[]).unwrap();
    let with = asked(&run, "with-prop");
    assert_eq!(with[0][..3], [Val::I32(1004), Val::I32(3), Val::I32(3)]);
    let set = asked(&run, "set-block");
    assert_eq!(set.len(), 1);
    assert_eq!(
        set[0][..10],
        [
            Val::I32(1),
            Val::I64(0),
            Val::I64(0),
            Val::I64(0),
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3),
            Val::I32(1006),
        ],
        "mod-self (the actor's second case), the space, the place, the new value"
    );
    assert_eq!(run.call("t.stage", &[]).unwrap(), [Val::I64(4)]);
    // What the cell holds already is no edit.
    run.call("t.set_stage", &[Val::I64(4)]).unwrap();
    assert_eq!(asked(&run, "set-block").len(), 1);
    // A bool is its index, an `i32`.
    assert_eq!(run.call("t.lit", &[]).unwrap(), [Val::I32(0)]);
    run.call("t.light", &[]).unwrap();
    assert_eq!(asked(&run, "set-block")[1][9], Val::I32(1007));
    assert_eq!(run.call("t.lit", &[]).unwrap(), [Val::I32(1)]);
    // Each property's slot is asked for once for the block's type.
    let slots = asked(&run, "prop-slot");
    assert_eq!(slots.len(), 2, "{slots:?}");
    // A cell of another type asks again.
    run.mem
        .write(CELL + CELL_TYPE, &8u32.to_le_bytes())
        .unwrap();
    let out = run.call("t.stage", &[]);
    assert_eq!(asked(&run, "prop-slot").len(), 3);
    assert!(
        failed(&run, out)
            .contains("the game's block definitions no longer give this block `stage`"),
        "{:?}",
        run.host.failing
    );
}

#[test]
fn a_property_set_outside_its_range_fails_in_words() {
    let (m, cell) = block_module();
    let mut run = bloom_run(&m, cell);
    let out = run.call("t.set_stage", &[Val::I64(0)]);
    assert_eq!(
        failed(&run, out),
        "`stage` was set below the lowest value the block's definition gives it"
    );
    let mut run = bloom_run(&m, cell);
    let out = run.call("t.set_stage", &[Val::I64(9)]);
    let said = failed(&run, out);
    assert!(
        said.contains("`stage` was set past the last value the block's definition gives it"),
        "{said}"
    );
    assert!(asked(&run, "set-block").is_empty());
}

#[test]
fn near_asks_the_engine_once_and_stops_at_the_first() {
    let (m, cell) = block_module();
    let mut run = bloom_run(&m, cell);
    assert_eq!(
        run.call("t.near_water", &[Val::I64(4)]).unwrap(),
        [Val::I32(1)]
    );
    let ids = asked(&run, "asset-id");
    let key = |run: &Machine<'_, Scripted>, p: Val, n: Val| {
        String::from_utf8(
            run.mem
                .read(p.i32() as u32, n.i32() as u32)
                .unwrap()
                .to_vec(),
        )
        .unwrap()
    };
    assert_eq!(key(&run, ids[0][0], ids[0][1]), "manifold:block");
    assert_eq!(key(&run, ids[0][2], ids[0][3]), "m:water");
    let near = asked(&run, "count-near");
    // The cell's world and place, the radius, `types` (the first case) of one
    // type, and the first found is enough.
    assert_eq!(
        near[0][..6],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3),
            Val::I32(4)
        ]
    );
    assert_eq!(near[0][6], Val::I32(0));
    assert_eq!(near[0][8..10], [Val::I32(1), Val::I32(1)]);
    assert_eq!(
        run.call("t.near_grass", &[Val::I64(16)]).unwrap(),
        [Val::I32(0)]
    );
    // Past what the engine looks at, in words (a setting the game changed: the
    // checker holds a number in the code to 1 to 16).
    let out = run.call("t.near_water", &[Val::I64(17)]);
    assert_eq!(failed(&run, out), "`near` looks from 1 to 16 blocks away");
}

#[test]
fn a_reward_is_received_and_nothing_is_no_call() {
    let (m, cell) = block_module();
    let mut run = bloom_run(&m, cell);
    let player = [
        Val::I64(9),
        Val::I64(0xAB),
        Val::I64(0xCD),
        Val::I64(1),
        Val::I64(2),
    ];
    let stack = |held: i32| [Val::I32(held), Val::I32(0), Val::I32(0), Val::I64(2)];
    let mut args = player.to_vec();
    args.extend(stack(0));
    run.call("t.give", &args).unwrap();
    assert!(asked(&run, "receive").is_empty());
    let mut args = player.to_vec();
    args.extend(stack(5));
    run.call("t.give", &args).unwrap();
    // The held stack to the player's lasting id.
    assert_eq!(
        asked(&run, "receive")[0][..3],
        [Val::I32(5), Val::I64(0xAB), Val::I64(0xCD)]
    );
}

/// An amount call the engine refuses with words of its own says them after ours:
/// `other("unknown-target")`, and `not-permitted`'s reason.
#[test]
fn a_refused_reward_says_the_engines_words() {
    let (m, cell) = block_module();
    let player = [
        Val::I64(9),
        Val::I64(0xAB),
        Val::I64(0xCD),
        Val::I64(1),
        Val::I64(2),
    ];
    for (case, code, said) in [
        (
            7u8,
            "unknown-target",
            "the amount call failed: unknown-target",
        ),
        (
            5,
            "no access",
            "the player's bag doesn't let this mod put items in it (its layout's access list): no access",
        ),
    ] {
        let mut run = bloom_run(&m, cell);
        // `result<_, amount-error>`: the case at 8, its words at 16 and 20.
        run.host
            .on("manifold:item/amounts#receive", move |cx, args| {
                let rp = args[3].i32() as u32;
                let at = cx.alloc(code.as_bytes());
                cx.u8(rp, 1);
                cx.u8(rp + 8, case);
                cx.u32(rp + 16, at);
                cx.u32(rp + 20, code.len() as u32);
                Ok(vec![])
            });
        let mut args = player.to_vec();
        args.extend([Val::I32(5), Val::I32(0), Val::I32(0), Val::I64(2)]);
        let out = run.call("t.give", &args);
        assert_eq!(failed(&run, out), said);
    }
}

// ---- The conveyor: a block type offering a trait [X3, E6 to E8] ---------------------
//
// The example's conveyor (`09-freeze-spell`), with the trait in its own mod. The
// engine calls `freeze` on one of its cells through `plugin-block-calls`; the
// thaw is a task owned by the cell, resumed from `take-due-on-blocks`; `thawed` is
// raised on the cell. The engine's values here: a conveyor is type 9, a value is
// 2000 + frozen, `frozen` is slot 6.

// The example's own trait (base-logic's `Freezable` as it shows it), which its
// conveyor offers whole: `thaw` is required since base-logic 0.3.0.
const FREEZABLE: &str =
    include_str!("../../../examples/scripts/09-freeze-spell/base__freezable.pta");
const CONVEYOR: &str =
    include_str!("../../../examples/scripts/09-freeze-spell/beltworks__conveyor.pta");
const CONVEYOR_DEF: &str =
    include_str!("../../../examples/scripts/09-freeze-spell/beltworks__conveyor.block.ron");
const BELT: u32 = 9;

fn conveyor() -> patina_manifold::Linked {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    let mut assets = Assets::parse("");
    assets.add_block(
        patina_manifold::block_defs::read("beltworks__conveyor.block.ron", CONVEYOR_DEF)
            .expect("the conveyor's definition"),
    );
    db.set_assets(assets);
    db.set_file("scripts/freezable.pta", FREEZABLE.to_string());
    db.set_file("scripts/conveyor.pta", CONVEYOR.to_string());
    let built = db.build("beltworks", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    built.linked.expect("it links")
}

fn varint(mut v: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

fn read_varint(bytes: &[u8], at: &mut usize) -> u64 {
    let mut v = 0u64;
    let mut shift = 0;
    loop {
        let byte = bytes[*at];
        *at += 1;
        v |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return v;
        }
        shift += 7;
    }
}

/// Where a stack (`Vec<TaskFrame>`) at `at` ends.
fn stack_end(bytes: &[u8], mut at: usize) -> usize {
    let frames = read_varint(bytes, &mut at);
    for _ in 0..frames {
        for _ in 0..3 {
            read_varint(bytes, &mut at);
        }
        let n = read_varint(bytes, &mut at) as usize;
        at += n;
    }
    at
}

#[test]
fn a_conveyor_offers_freezable_on_its_cells() {
    let linked = conveyor();
    let imports: Vec<String> = linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module, i.name))
        .collect();
    for want in [
        "#start-on-block",
        "#take-due-on-blocks",
        "#raise-on-block",
        "#block-at",
        "#with-prop",
        "#set-block",
    ] {
        assert!(
            imports.iter().any(|i| i.ends_with(want)),
            "{want} in {imports:#?}"
        );
    }
    assert!(
        linked
            .pir
            .exports
            .iter()
            .any(|e| e.name.contains("plugin-block-calls") && e.name.ends_with("#call-on-block")),
        "the block calls' export"
    );
    // Its offers are declared under the block type's offer id, not a component's.
    let id = varint(patina_manifold::blocks::block_offer_id(
        "beltworks:conveyor",
    ));
    assert!(
        linked
            .manifold()
            .declarations
            .windows(id.len())
            .any(|w| w == id.as_slice()),
        "the block's offer id in the declarations"
    );
}

/// The engine's block values, block edits, block tasks and raise, for the
/// conveyor; and the bundle a call lends.
fn belt_host() -> Scripted {
    let mut h = Scripted::new();
    h.on("manifold:world/world-edit#block-at", |cx, args| {
        let rp = args[5].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 2000);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#prop-slot", |cx, args| {
        let rp = args[3].i32() as u32;
        assert_eq!(cx.text(args[1], args[2]), "frozen");
        cx.u8(rp, 0);
        cx.u32(rp + 4, 6);
        cx.u8(rp + 8, 1);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#prop", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, args[0].i32() as u32 - 2000);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#with-prop", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 2000 + args[2].i32() as u32);
        Ok(vec![])
    });
    h.on("manifold:world/world-edit#set-block", |cx, args| {
        cx.u8(args[10].i32() as u32, 0);
        Ok(vec![])
    });
    // `result<u64, task-error>`: the id at 8.
    h.on("manifold:core/tasks#start-on-block", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 77);
        Ok(vec![])
    });
    h.on(
        "manifold:ecs/resource-bundle#[resource-drop]resource-bundle-handle",
        |_, _| Ok(vec![]),
    );
    h.on("manifold:entity/messages#raise-on-block", |cx, args| {
        cx.u8(args[10].i32() as u32, 0);
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![Val::I64(100)])
    });
    // No entity's tasks are due.
    h.on("manifold:core/tasks#take-due", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u32(rp, 0);
        cx.u32(rp + 4, 0);
        Ok(vec![])
    });
    for name in ["pause", "finish"] {
        h.on(&format!("manifold:core/tasks#{name}"), |cx, args| {
            cx.u8(args.last().unwrap().i32() as u32, 0);
            Ok(vec![])
        });
    }
    h
}

/// The bytes at `(ptr, len)` in the run's memory.
fn bytes(run: &Machine<'_, Scripted>, ptr: Val, len: Val) -> Vec<u8> {
    run.mem
        .read(ptr.i32() as u32, len.i32() as u32)
        .unwrap()
        .to_vec()
}

/// `take-due-on-blocks` answering `due`.
fn due_on_blocks(h: &mut Scripted, due: Vec<u8>) {
    h.on("manifold:core/tasks#take-due-on-blocks", move |cx, args| {
        let rp = args[2].i32() as u32;
        let at = cx.alloc(&due);
        cx.u32(rp, at);
        cx.u32(rp + 4, due.len() as u32);
        Ok(vec![])
    });
}

/// A block type may offer a trait whose function can fail (P0439 retired,
/// trait-remainders): its entry answers the error's value and the export says
/// `failed`, as a component's offered function does; the host undoes the call.
#[test]
fn a_block_types_offered_function_that_fails_answers_failed() {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    let mut assets = Assets::parse("");
    assets.add_block(
        patina_manifold::block_defs::read("beltworks__conveyor.block.ron", CONVEYOR_DEF)
            .expect("the conveyor's definition"),
    );
    db.set_assets(assets);
    db.set_file(
        "scripts/risky.pta",
        "pub enum Short { frozen }

pub trait Risky {
    fn take(n: int) -> int fails Short
}
"
        .to_string(),
    );
    db.set_file(
        "scripts/conveyor.pta",
        "block Conveyor: Risky {
    fn take(n: int) -> int fails Short {
        if block.frozen {
            fail .frozen
        }
        return n
    }
}
"
        .to_string(),
    );
    let built = db.build("beltworks", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = built.linked.expect("it links");
    let take = patina_manifold::offers::function_id("beltworks", "Conveyor.take");
    // The engine's call: `take(3)` on a cell whose value 2000 + frozen says
    // whether it is frozen (the belt host answers 2000: not frozen; 2001: frozen).
    let call = |frozen: bool| -> (u8, Vec<u8>) {
        let mut host = belt_host();
        if frozen {
            host.on("manifold:world/world-edit#block-at", |cx, args| {
                let rp = args[5].i32() as u32;
                cx.u8(rp, 0);
                cx.u32(rp + 4, 2001);
                Ok(vec![])
            });
        }
        let mut run = Machine::new(&linked.pir, host);
        const ARGS: u32 = 3 << 20;
        run.mem.ensure(ARGS + 16);
        run.mem.write(ARGS, &[6]).unwrap();
        let reply = run
            .call(
                "patina.export.block_call",
                &[
                    Val::I32(1),
                    Val::I32(0),
                    Val::I32(0),
                    Val::I32(1),
                    Val::I64(0x1111),
                    Val::I64(0x2222),
                    Val::I32(5),
                    Val::I32(64),
                    Val::I32(-3),
                    Val::I32(BELT as i32),
                    Val::I64(take as i64),
                    Val::I32(ARGS as i32),
                    Val::I32(1),
                ],
            )
            .unwrap();
        let at = reply[0].i32() as u32;
        let tag = run.mem.read(at, 1).unwrap()[0];
        let ptr = u32::from_le_bytes(run.mem.read(at + 4, 4).unwrap().try_into().unwrap());
        let len = u32::from_le_bytes(run.mem.read(at + 8, 4).unwrap().try_into().unwrap());
        (tag, run.mem.read(ptr, len).unwrap().to_vec())
    };
    // Not frozen: returned, 3 (a zigzag varint, 6).
    assert_eq!(call(false), (0, vec![6]));
    // Frozen: failed, the error's case (`frozen`, case 0).
    assert_eq!(call(true), (1, vec![0]));
}

#[test]
fn freezing_a_conveyor_sets_its_cell_and_its_thaw_waits_on_the_cell() {
    let linked = conveyor();
    let mut run = Machine::new(&linked.pir, belt_host());
    // The engine's call: `freeze(5s)` on the conveyor at (5, 64, -3).
    const ARGS: u32 = 3 << 20;
    run.mem.ensure(ARGS + 16);
    run.mem.write(ARGS, &5.0f64.to_le_bytes()).unwrap();
    let freeze = patina_manifold::offers::function_id("beltworks", "Conveyor.freeze");
    let reply = run
        .call(
            "patina.export.block_call",
            &[
                Val::I32(1),
                Val::I32(0),
                Val::I32(0),
                Val::I32(1),
                Val::I64(0x1111),
                Val::I64(0x2222),
                Val::I32(5),
                Val::I32(64),
                Val::I32(-3),
                Val::I32(BELT as i32),
                Val::I64(freeze as i64),
                Val::I32(ARGS as i32),
                Val::I32(8),
            ],
        )
        .unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    // returned, nothing.
    assert_eq!(run.mem.read(reply[0].i32() as u32, 1).unwrap(), [0]);
    // Frozen, set on its own cell as the mod.
    let set = asked(&run, "set-block");
    assert_eq!(set.len(), 1);
    assert_eq!(
        set[0][4..10],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3),
            Val::I32(2001),
        ]
    );
    // The thaw: a task owned by the cell, its world high half first and each
    // half big-endian, its place zigzag, its type, then the stack.
    let start = asked(&run, "start-on-block");
    let spawn = bytes(&run, start[0][0], start[0][1]);
    let owner: Vec<u8> = [
        &0x1111u64.to_be_bytes()[..],
        &0x2222u64.to_be_bytes()[..],
        &[10, 0x80, 0x01, 5],
        &varint(u64::from(BELT)),
    ]
    .concat();
    assert_eq!(spawn[..owner.len()], owner[..]);
    assert_eq!(
        stack_end(&spawn, owner.len()),
        spawn.len(),
        "one stack after the owner"
    );

    // Its first turn (`woke-by: started`): it waits, and the task pauses.
    let due = |stack: &[u8], woke: &[u8]| -> Vec<u8> {
        [&[1u8][..], &varint(77), &owner, stack, woke].concat()
    };
    due_on_blocks(&mut run.host, due(&spawn[owner.len()..], &[0]));
    run.call("patina.sys.tasks", &[Val::I32(1)]).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    let pause = asked(&run, "pause");
    assert_eq!(pause.len(), 1, "it waits");
    assert_eq!(pause[0][0], Val::I64(77));
    assert!(asked(&run, "raise-on-block").is_empty());
    let paused = bytes(&run, pause[0][1], pause[0][2]);
    let stack = paused[..stack_end(&paused, 0)].to_vec();

    // Its time comes: the cell thaws, `thawed` is raised on it, and the task ends.
    let woke: Vec<u8> = [&[1u8][..], &varint(200)].concat();
    due_on_blocks(&mut run.host, due(&stack, &woke));
    // The cell holds the frozen conveyor now.
    run.host
        .on("manifold:world/world-edit#block-at", |cx, args| {
            let rp = args[5].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 4, 2001);
            Ok(vec![])
        });
    run.call("patina.sys.tasks", &[Val::I32(1)]).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    let set = asked(&run, "set-block");
    assert_eq!(set.len(), 2);
    assert_eq!(set[1][9], Val::I32(2000), "thawed");
    let raised = asked(&run, "raise-on-block");
    assert_eq!(raised.len(), 1);
    assert_eq!(
        raised[0][..5],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3),
        ]
    );
    assert_eq!(bytes(&run, raised[0][5], raised[0][6]), b"conveyor.thawed");
    assert_eq!(asked(&run, "finish").len(), 1, "it ends");
}

// ---- The block handler system: host events 27 to 29 [B1, B4, B5] -----------------
//
// A bloom whose timer grows it at night near water, whose use resets it, and whose
// catch-up adds half the runs it missed. The engine's values here: the bloom is
// type 7, a value is 1000 + stage; water is type 21 and near every cell.

const BLOOM_HANDLERS: &str = "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        if !world.clock.is_night { return }
        if !block.near(@m:water, within: 4) { return }
        if block.stage < 4 { block.stage += 1 }
    }

    on use(player: Player) {
        block.stage = 0
    }

    on catch_up(missed: int, away: time) {
        block.stage = min(block.stage + missed div 2, 4)
    }
}
";
const BLOOM_HANDLERS_DEF: &str = r#"Block(
    name: "m:bloom",
    properties: [(name: "stage", kind: Int(min: 0, max: 4), default: 0)],
    traits: { "manifold:usable": true },
)"#;
const TIMER_KEY: &str = "m:Bloom.every ~grow_time";

fn bloom_handlers() -> patina_manifold::Linked {
    bloom_mod(BLOOM_HANDLERS)
}

/// The mod `m` of the bloom script `src`, against the bloom's definition.
fn bloom_mod(src: &str) -> patina_manifold::Linked {
    let built = bloom_built(src, BLOOM_HANDLERS_DEF);
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    built.linked.expect("it links")
}

/// A block's own code has no entity: a bare `play_cue(…, at:)` reaches the world
/// from it, through the host's sound at a place, and `block.position` is its cell
/// [A6; the owner's decision, 2026-12-05].
#[test]
fn a_blocks_own_code_plays_a_cue_at_a_place() {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    let mut assets = Assets::parse(
        "block m:water
item m:petal
sound m:pop
",
    );
    assets.add_block(
        patina_manifold::block_defs::read("bloom.ron", BLOOM_HANDLERS_DEF).expect("a definition"),
    );
    db.set_assets(assets);
    db.set_file(
        "scripts/bloom.pta",
        "block Bloom {
    on use(by: Player) {
        let p = block.position
        play_cue(@m:pop, at: p.x * 1m * .east + p.y * 1m * .up + p.z * 1m * .south)
    }
}
"
        .to_string(),
    );
    let built = db.build("m", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = built.linked.expect("it links");
    assert!(format!("{:?}", linked.pir).contains("patina.host.play_cue"));
}

/// The build of the mod `m` of the bloom script `src`, against the definition
/// `def`.
fn bloom_built(src: &str, def: &str) -> patina_db::Build {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    let mut assets = Assets::parse(
        "block m:water
item m:petal
",
    );
    assets.add("loot_table", "m:bloom_pick");
    assets.add_block(patina_manifold::block_defs::read("bloom.ron", def).expect("a definition"));
    db.set_assets(assets);
    db.set_file("scripts/bloom.pta", src.to_string());
    db.build("m", &Default::default())
}

/// A cell in a record: the world's 16 bytes, the place's three zigzag numbers.
fn cell_bytes(pos: [i32; 3]) -> Vec<u8> {
    let mut out = [&0x1111u64.to_be_bytes()[..], &0x2222u64.to_be_bytes()[..]].concat();
    for v in pos {
        out.extend(varint(((v << 1) ^ (v >> 31)) as u32 as u64));
    }
    out
}

fn text_bytes(s: &str) -> Vec<u8> {
    [varint(s.len() as u64), s.as_bytes().to_vec()].concat()
}

/// The engine's answers for the bloom, `stage` the cell's stage.
fn bloom_host(stage: u32) -> Scripted {
    let mut h = Scripted::new();
    h.on("manifold:world/world-edit#block-at", move |cx, args| {
        let rp = args[5].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 1000 + stage);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#type-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, BLOOM);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#asset-id", |cx, args| {
        let rp = args[4].i32() as u32;
        let id = match cx.text(args[2], args[3]).as_str() {
            "m:bloom" => BLOOM,
            "m:water" => WATER,
            other => panic!("asked for {other}"),
        };
        cx.u8(rp, 0);
        cx.u8(rp + 4, 1);
        cx.u32(rp + 8, id);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#prop-slot", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 3);
        cx.u8(rp + 8, 0);
        cx.u32(rp + 12, 0);
        cx.u32(rp + 16, 4);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#prop", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, args[0].i32() as u32 - 1000);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#with-prop", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 1000 + args[2].i32() as u32);
        Ok(vec![])
    });
    h.on("manifold:world/world-edit#set-block", |cx, args| {
        cx.u8(args[10].i32() as u32, 0);
        Ok(vec![])
    });
    // `option<sun>`: night.
    h.on("manifold:world/world-time#sun-of", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 8, 1);
        Ok(vec![])
    });
    h.on("manifold:world/world-edit#count-near", |cx, args| {
        let rp = args[10].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#default-value", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 1000);
        Ok(vec![])
    });
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    // Block-timer guards: a timer held in one world, or let go there.
    h.on("manifold:world/block-ticks#pause-in", |_, _| {
        Ok(vec![Val::I32(1)])
    });
    h.on("manifold:world/block-ticks#resume-in", |_, _| {
        Ok(vec![Val::I32(1)])
    });
    // A timer's or catch-up's cells marked as they commit (D06).
    h.on("manifold:core/host-events#handled-parts", |_, _| Ok(vec![]));
    // The bloom's kind settings: `[("grow_time", "480.0")]`, as RON text.
    h.on("manifold:storage/kind-settings#of", |cx, args| {
        let rp = args[4].i32() as u32;
        let settings = [varint(1), text_bytes("grow_time"), text_bytes("480.0")].concat();
        cx.list_at(rp, 1, 4, &settings);
        Ok(vec![])
    });
    h
}

/// The block system's run over one record (`tick`, then `event`).
fn heard(linked: &patina_manifold::Linked, stage: u32, event: Vec<u8>) -> Machine<'_, Scripted> {
    let mut h = bloom_host(stage);
    let records = [varint(1), varint(1), event].concat();
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[0].i32() as u32;
        let at = cx.alloc(&records);
        cx.u32(rp, at);
        cx.u32(rp + 4, records.len() as u32);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    run.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)])
        .unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    run
}

/// The value each `set-block` set, and where.
fn set(run: &Machine<'_, Scripted>) -> Vec<([Val; 3], Val)> {
    asked(run, "set-block")
        .into_iter()
        .map(|a| ([a[6], a[7], a[8]], a[9]))
        .collect()
}

#[test]
fn a_timer_run_grows_each_cell_it_names() {
    let linked = bloom_handlers();
    // 28: `BlockTimerRuns { timer, runs: [two cells] }`.
    let event = [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(2),
        cell_bytes([5, 64, -3]),
        varint(1002),
        cell_bytes([6, 64, -3]),
        varint(1002),
    ]
    .concat();
    let run = heard(&linked, 2, event);
    assert_eq!(
        set(&run),
        [
            ([Val::I32(5), Val::I32(64), Val::I32(-3)], Val::I32(1003)),
            ([Val::I32(6), Val::I32(64), Val::I32(-3)], Val::I32(1003)),
        ]
    );
    assert_eq!(asked(&run, "handled").len(), 1);
}

#[test]
fn a_use_runs_the_used_types_handler() {
    let linked = bloom_handlers();
    // 27: `BlockEvent { space, pos, value, what: used { peer, player, body,
    // body_id } }`.
    let event = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1004),
        varint(3),
        varint(9),
        vec![0xAB; 16],
        varint(70),
        varint(700),
    ]
    .concat();
    let run = heard(&linked, 4, event);
    assert_eq!(
        set(&run),
        [([Val::I32(5), Val::I32(64), Val::I32(-3)], Val::I32(1000))]
    );
}

/// An event a block raises on its cell (`emit`) is heard by its type's own
/// handler, on that cell, with the event's values (26) [E8].
#[test]
fn a_blocks_own_event_is_heard_on_its_cell() {
    let linked = bloom_mod(
        "block Bloom {
    event ripe(by: int)

    on use(player: Player) {
        emit ripe(3)
    }

    on ripe(by: int) {
        block.stage = min(max(by, 0), 4)
    }
}
",
    );
    // 26: `BlockScriptEvent { space, pos, block_type, key, args, public }`.
    let event = |key: &str, ty: u32| {
        [
            varint(26),
            cell_bytes([5, 64, -3]),
            varint(u64::from(ty)),
            text_bytes(key),
            // `ripe(3)`: its values as a call writes them, 3 zigzagged.
            varint(1),
            varint(6),
            vec![0],
        ]
        .concat()
    };
    let run = heard(&linked, 1, event("m:bloom.ripe", BLOOM));
    assert_eq!(
        set(&run),
        [([Val::I32(5), Val::I32(64), Val::I32(-3)], Val::I32(1003))]
    );
    // Another event's key, or a cell no longer a bloom's: nothing runs.
    assert!(set(&heard(&linked, 1, event("m:bloom.wilted", BLOOM))).is_empty());
    assert!(set(&heard(&linked, 1, event("m:bloom.ripe", WATER))).is_empty());
}

#[test]
fn a_catch_up_hears_its_timers_missed_runs() {
    let linked = bloom_handlers();
    // 29: `BlockCatchUps { block_type, calls: [{ space, pos, value, away,
    // missed: [(timer, runs)] }] }`: 3 missed of its own timer, 99 of another.
    let event = [
        varint(29),
        text_bytes("m:bloom"),
        varint(1),
        cell_bytes([5, 64, -3]),
        varint(1000),
        varint(2400),
        varint(2),
        text_bytes("other:Mod.every 1s"),
        varint(99),
        text_bytes(TIMER_KEY),
        varint(3),
    ]
    .concat();
    let run = heard(&linked, 0, event);
    // min(0 + 3 div 2, 4)
    assert_eq!(
        set(&run),
        [([Val::I32(5), Val::I32(64), Val::I32(-3)], Val::I32(1001))]
    );
}

/// `world.set_block` acts as the player who caused the run (a use), and as the
/// mod in any other run [B6].
#[test]
fn set_block_acts_as_whoever_caused_the_run() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        world.set_block(block.position.above, to: @m:bloom) ?? return
    }

    on use(player: Player) {
        world.set_block(block.position.above, to: @m:bloom) ?? return
    }
}
",
    );
    let actor = |run: &Machine<'_, Scripted>| {
        let a = asked(run, "set-block");
        assert_eq!(a.len(), 1);
        // The cell above, set to the type's default value.
        assert_eq!(
            a[0][6..10],
            [Val::I32(5), Val::I32(65), Val::I32(-3), Val::I32(1000)]
        );
        a[0][..4].to_vec()
    };
    let timer = [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(1),
        cell_bytes([5, 64, -3]),
        varint(1000),
    ]
    .concat();
    // `actor` is `player(player-ref)` (case 0) or `mod-self` (case 1).
    assert_eq!(actor(&heard(&linked, 0, timer))[0], Val::I32(1), "the mod");
    let used = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1000),
        varint(3),
        varint(9),
        [0x0Au8; 8]
            .iter()
            .chain([0x0Bu8; 8].iter())
            .copied()
            .collect(),
        varint(70),
        varint(700),
    ]
    .concat();
    assert_eq!(
        actor(&heard(&linked, 0, used)),
        [
            Val::I32(0),
            Val::I64(9),
            Val::I64(0x0A0A_0A0A_0A0A_0A0A),
            Val::I64(0x0B0B_0B0B_0B0B_0B0B),
        ],
        "the player who used it"
    );
}

// ---- Wide things: a mod that can need a block's lasting form [X3, E7] -------------
//
// A mod whose own block offers a trait it searches, or that keeps a found thing
// across a `wait`, has wide things: each is its handle, its offer and its lasting
// form. Its own blocks are called directly with the cell, never through the host;
// a kept block is called by its cell. The engine's values here: the belt is type
// 9, a value is 2000 + frozen; the keeper is entity 40, lasting id 4000.

const WIDE_TRAIT: &str = "pub trait Freezable {
    fn freeze(duration: time) acts
}
";
const WIDE_BELT: &str = "block Belt: Freezable {
    fn freeze(duration: time) acts {
        block.frozen = true
    }
}
";
const WIDE_BELT_DEF: &str = r#"Block(
    name: "m:belt",
    properties: [(name: "frozen", kind: Bool, default: false)],
)"#;
const KEEPER: (u64, u64) = (40, 4000);

/// The mod `m`: the trait, the belt block, and `keeper`.
fn wide_mod(keeper: &str) -> patina_manifold::Linked {
    wide_mod_with(keeper, "")
}

/// [`wide_mod`], with these assets declared too.
fn wide_mod_with(keeper: &str, declared: &str) -> patina_manifold::Linked {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    let mut assets = Assets::parse(declared);
    assets.add_block(
        patina_manifold::block_defs::read("belt.ron", WIDE_BELT_DEF).expect("a definition"),
    );
    db.set_assets(assets);
    db.set_file("scripts/freezable.pta", WIDE_TRAIT.to_string());
    db.set_file("scripts/belt.pta", WIDE_BELT.to_string());
    db.set_file("scripts/keeper.pta", keeper.to_string());
    let built = db.build("m", &Default::default());
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    built.linked.expect("it links")
}

/// One `found-thing` (88 bytes): the belt at (5, 64, -3), a block of the mod's own.
fn found_belt() -> Vec<u8> {
    let mut row = vec![0u8; 88];
    row[..8].copy_from_slice(&77u64.to_le_bytes());
    let offer = patina_manifold::blocks::block_offer_id("m:belt");
    row[40..48].copy_from_slice(&offer.to_le_bytes());
    // lasting: cell (case 1) at 48, its world and place at 56.
    row[48] = 1;
    row[56..64].copy_from_slice(&0x1111u64.to_le_bytes());
    row[64..72].copy_from_slice(&0x2222u64.to_le_bytes());
    for (k, v) in [5i32, 64, -3].iter().enumerate() {
        row[72 + 4 * k..76 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    row
}

/// The engine for the keeper and the belt.
fn wide_host() -> Scripted {
    let mut h = belt_host();
    h.server = true;
    h.on("manifold:entity/entity#offering-near", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.list_at(rp, 0, 4, &found_belt());
        cx.u32(rp + 8, 1);
        Ok(vec![])
    });
    // The keeper's row, for `entity.position`.
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let rp = args[3].i32() as u32;
        let mut rows = Vec::new();
        rows.extend_from_slice(&1u32.to_le_bytes());
        rows.extend_from_slice(&1u32.to_le_bytes());
        rows.extend_from_slice(&[0u8; 16]);
        rows.extend_from_slice(&KEEPER.0.to_le_bytes());
        rows.extend_from_slice(&KEEPER.1.to_le_bytes());
        rows.extend_from_slice(&1u32.to_le_bytes());
        rows.extend_from_slice(&0u32.to_le_bytes());
        rows.extend_from_slice(&0u64.to_le_bytes());
        for c in [5.0f64, 64.0, 0.0] {
            rows.extend_from_slice(&c.to_le_bytes());
        }
        rows.extend_from_slice(&[0u8; 8]);
        cx.list_at(rp, 0, 4, &rows);
        Ok(vec![])
    });
    h.on("manifold:world/block-values#type-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, BELT);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#asset-id", |cx, args| {
        let rp = args[4].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 4, 1);
        cx.u32(rp + 8, BELT);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, KEEPER.0);
        Ok(vec![])
    });
    h
}

#[test]
fn a_mods_own_block_found_by_search_is_called_directly() {
    let linked = wide_mod(
        "component Keeper {
    on use(player: Player) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            thing.freeze(2s)
        }
    }
}
",
    );
    let mut h = wide_host();
    h.parts.insert(
        (KEEPER.0, patina_manifold::decls::type_id("m:keeper")),
        vec![],
    );
    let mut run = Machine::new(&linked.pir, h);
    let player = [
        Val::I64(9),
        Val::I64(1),
        Val::I64(2),
        Val::I64(3),
        Val::I64(4),
    ];
    let mut args = vec![
        Val::I32(0),
        Val::I64(KEEPER.0 as i64),
        Val::I64(KEEPER.1 as i64),
    ];
    args.extend(player);
    run.call("Keeper.use", &args).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    assert_eq!(asked(&run, "offering-near").len(), 1, "found by one search");
    assert!(asked(&run, "call-on").is_empty(), "never through the host");
    let set = asked(&run, "set-block");
    assert_eq!(set.len(), 1, "frozen, directly");
    assert_eq!(
        set[0][4..10],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3),
            Val::I32(2001),
        ],
        "on the cell it was found at"
    );
}

#[test]
fn a_found_block_kept_across_a_wait_is_called_by_its_cell() {
    let linked = wide_mod(
        "component Keeper {
    on use(player: Player) {
        start later()
    }

    fn later() {
        let thing = world.all(Freezable, within: 6m, of: entity.position).first
        wait 1s
        thing?.freeze(2s)
    }
}
",
    );
    let keeper = patina_manifold::decls::type_id("m:keeper");
    let mut h = wide_host();
    h.parts.insert((KEEPER.0, keeper), vec![]);
    // `result<u64, task-error>`: the task's id at 8.
    h.on("manifold:core/tasks#start", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 5);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    let mut args = vec![
        Val::I32(0),
        Val::I64(KEEPER.0 as i64),
        Val::I64(KEEPER.1 as i64),
    ];
    args.extend([
        Val::I64(9),
        Val::I64(1),
        Val::I64(2),
        Val::I64(3),
        Val::I64(4),
    ]);
    run.call("Keeper.use", &args).unwrap();
    let start = asked(&run, "start");
    let spawn = bytes(&run, start[0][0], start[0][1]);
    // `TaskSpawn { owner { entity, component }, stack }`: the stack after the owner.
    let mut at = 0;
    read_varint(&spawn, &mut at);
    read_varint(&spawn, &mut at);
    let stack = spawn[at..].to_vec();
    let owner = [varint(KEEPER.1), varint(keeper)].concat();
    let due = |stack: &[u8], woke: &[u8]| -> Vec<u8> {
        [&[1u8][..], &varint(5), &owner, stack, woke].concat()
    };
    let take_due = |h: &mut Scripted, due: Vec<u8>| {
        h.on("manifold:core/tasks#take-due", move |cx, args| {
            let rp = args[2].i32() as u32;
            let at = cx.alloc(&due);
            cx.u32(rp, at);
            cx.u32(rp + 4, due.len() as u32);
            Ok(vec![])
        });
    };
    // Its first turn: it finds the belt, and waits.
    take_due(&mut run.host, due(&stack, &[0]));
    run.call("patina.sys.tasks", &[Val::I32(1)]).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    assert_eq!(asked(&run, "offering-near").len(), 1);
    assert!(asked(&run, "set-block").is_empty(), "not yet");
    let pause = asked(&run, "pause");
    assert_eq!(pause.len(), 1, "it waits");
    let paused = bytes(&run, pause[0][1], pause[0][2]);
    let kept = paused[..stack_end(&paused, 0)].to_vec();
    // A tick later: the kept thing is the belt's cell, called directly; nothing
    // is searched again.
    let woke: Vec<u8> = [&[1u8][..], &varint(140)].concat();
    take_due(&mut run.host, due(&kept, &woke));
    run.call("patina.sys.tasks", &[Val::I32(1)]).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    assert_eq!(asked(&run, "offering-near").len(), 1, "not searched again");
    assert!(asked(&run, "call-on").is_empty());
    let set = asked(&run, "set-block");
    assert_eq!(set.len(), 1);
    assert_eq!(
        set[0][4..10],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3),
            Val::I32(2001),
        ]
    );
}

/// A block's setting is its kind's, read with `kind-settings.of` for the runs it
/// is handed to: a data patch reaches the running script [B1].
#[test]
fn a_blocks_setting_is_read_from_its_kind() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min
    let cap = 3

    on every ~grow_time {
        if block.stage < cap { block.stage = min(block.stage + 1, 4) }
    }
}
",
    );
    let event = [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(1),
        cell_bytes([5, 64, -3]),
        varint(1002),
    ]
    .concat();
    let run = |cap: &'static str| {
        let mut h = bloom_host(2);
        // The kind's settings, in the order the mod declared them.
        h.on("manifold:storage/kind-settings#of", move |cx, args| {
            assert_eq!(cx.text(args[0], args[1]), "manifold:block");
            assert_eq!(cx.text(args[2], args[3]), "m:bloom");
            let rp = args[4].i32() as u32;
            let settings = [
                varint(2),
                text_bytes("grow_time"),
                text_bytes("480.0"),
                text_bytes("cap"),
                text_bytes(cap),
            ]
            .concat();
            cx.list_at(rp, 1, 4, &settings);
            Ok(vec![])
        });
        let records = [varint(1), varint(1), event.clone()].concat();
        h.on("manifold:core/host-events#take-events", move |cx, args| {
            let rp = args[0].i32() as u32;
            let at = cx.alloc(&records);
            cx.u32(rp, at);
            cx.u32(rp + 4, records.len() as u32);
            Ok(vec![])
        });
        let mut m = Machine::new(&linked.pir, h);
        m.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)])
            .unwrap();
        assert!(m.host.failing.is_empty(), "{:?}", m.host.failing);
        set(&m).len()
    };
    // At stage 2: a cap of 3 lets it grow; one the kind sets to 2 doesn't.
    assert_eq!(run("3"), 1, "grown");
    assert_eq!(run("2"), 0, "held by the kind's setting");
}

// ---- blocks-1: edits, items and events [B3, B6, B7] -------------------------------------

/// The block system's run over one record, on host `h`.
fn heard_on(
    linked: &patina_manifold::Linked,
    mut h: Scripted,
    event: Vec<u8>,
) -> Machine<'_, Scripted> {
    let records = [varint(1), varint(1), event].concat();
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[0].i32() as u32;
        let at = cx.alloc(&records);
        cx.u32(rp, at);
        cx.u32(rp + 4, records.len() as u32);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    run.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)])
        .unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    run
}

/// A timer run of the bloom at (5, 64, -3), at stage `stage`.
fn bloom_timer(stage: u32) -> Vec<u8> {
    [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(1),
        cell_bytes([5, 64, -3]),
        varint(1000 + u64::from(stage)),
    ]
    .concat()
}

/// A player's use of the bloom at (5, 64, -3): peer 9, lasting id 0x0A…/0x0B…,
/// body 70 (lasting id 700).
fn bloom_used(stage: u32) -> Vec<u8> {
    [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1000 + u64::from(stage)),
        varint(3),
        varint(9),
        [0x0Au8; 8]
            .iter()
            .chain([0x0Bu8; 8].iter())
            .copied()
            .collect(),
        varint(70),
        varint(700),
    ]
    .concat()
}

/// `world.can_edit(p)` asks `may-edit` as the run's edits act (the mod in a
/// timer, the player in a use), and `by:` asks as that player; any refusal is no
/// [B6; blocks-1].
#[test]
fn can_edit_asks_as_the_run_or_as_by() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        if world.can_edit(block.position.above) {
            block.stage = 1
        }
    }

    on use(player: Player) {
        if world.can_edit(block.position.above) && world.can_edit(block.position.below, by: player) {
            block.stage = 2
        }
    }
}
",
    );
    // The engine lets a player edit and refuses the mod (`protected`).
    let host = || {
        let mut h = bloom_host(0);
        h.on("manifold:world/world-edit#may-edit", |cx, args| {
            let rp = args[9].i32() as u32;
            if args[0].i32() == 0 {
                cx.u8(rp, 0);
            } else {
                cx.u8(rp, 1);
                cx.u8(rp + 4, 1);
                let words = cx.alloc(b"a claim");
                cx.u32(rp + 8, words);
                cx.u32(rp + 12, 7);
            }
            Ok(vec![])
        });
        h
    };
    let run = heard_on(&linked, host(), bloom_timer(0));
    let asked_as: Vec<i32> = asked(&run, "may-edit").iter().map(|a| a[0].i32()).collect();
    assert_eq!(asked_as, [1], "the mod, refused");
    assert!(set(&run).is_empty());
    let run = heard_on(&linked, host(), bloom_used(0));
    let a = asked(&run, "may-edit");
    assert_eq!(a.len(), 2);
    for (k, y) in [(0, 65), (1, 63)] {
        assert_eq!(
            a[k][..4],
            [
                Val::I32(0),
                Val::I64(9),
                Val::I64(0x0A0A_0A0A_0A0A_0A0A),
                Val::I64(0x0B0B_0B0B_0B0B_0B0B),
            ],
            "the player"
        );
        assert_eq!(a[k][6..9], [Val::I32(5), Val::I32(y), Val::I32(-3)]);
    }
    assert_eq!(set(&run).len(), 1, "both may: grown");
}

/// `world.break_block(p)` breaks as the run's edits act, its items dropping
/// unless `drops: false`; `.busy` reaches the script's `??` [B6; blocks-1].
#[test]
fn break_block_breaks_as_the_run_and_its_refusals_reach_the_script() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        world.break_block(block.position.above, drops: false) ?? return
        block.stage = 3
    }

    on use(player: Player) {
        world.break_block(block.position.below) ?? return
        block.stage = 2
    }
}
",
    );
    // `busy` (case 2) below the bloom; anything else breaks.
    let host = || {
        let mut h = bloom_host(0);
        h.on("manifold:world/world-edit#break-block", |cx, args| {
            let rp = args[10].i32() as u32;
            if args[7].i32() == 63 {
                cx.u8(rp, 1);
                cx.u8(rp + 4, 2);
            } else {
                cx.u8(rp, 0);
                cx.u8(rp + 4, 1);
                cx.u32(rp + 8, 2000);
            }
            Ok(vec![])
        });
        h
    };
    let run = heard_on(&linked, host(), bloom_timer(0));
    let a = asked(&run, "break-block");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0][0], Val::I32(1), "the mod");
    assert_eq!(
        a[0][6..10],
        [Val::I32(5), Val::I32(65), Val::I32(-3), Val::I32(0)],
        "above, no drops"
    );
    assert_eq!(set(&run).len(), 1, "broken, then grown");
    let run = heard_on(&linked, host(), bloom_used(0));
    let a = asked(&run, "break-block");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0][0], Val::I32(0), "the player");
    assert_eq!(a[0][9], Val::I32(1), "drops by default");
    assert!(set(&run).is_empty(), "busy: the script returned");
}

/// The block system's run over one record on host `h`, failing: what it said.
fn heard_failing(linked: &patina_manifold::Linked, mut h: Scripted, event: Vec<u8>) -> String {
    let records = [varint(1), varint(1), event].concat();
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[0].i32() as u32;
        let at = cx.alloc(&records);
        cx.u32(rp, at);
        cx.u32(rp + 4, records.len() as u32);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    let out = run.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)]);
    failed(&run, out)
}

/// `world.drop(stack, at:)` places the held stack on the ground at the middle of
/// the place, in the cell's world, held for nobody, by the default policy; a
/// refusal fails the run in words [B7; blocks-1].
#[test]
fn a_drop_goes_on_the_ground_at_the_places_middle() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on use(player: Player) {
        world.drop(ItemStack.mint(@m:petal, count: 2, reason: \"picked\"), at: block.position.above)
    }
}
",
    );
    let host = |refuse: bool| {
        let mut h = bloom_host(0);
        // `result<held, amount-error>`: the held value at 8.
        h.on("manifold:item/amounts#mint-stack", |cx, args| {
            let rp = args[7].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 8, 5);
            Ok(vec![])
        });
        h.on("manifold:item/amounts#place", move |cx, args| {
            let rp = args[3].i32() as u32;
            if refuse {
                let code = cx.alloc(b"unloaded");
                cx.u8(rp, 1);
                cx.u8(rp + 8, 7);
                cx.u32(rp + 16, code);
                cx.u32(rp + 20, 8);
            } else {
                cx.u8(rp, 0);
            }
            Ok(vec![])
        });
        h
    };
    let run = heard_on(&linked, host(false), bloom_used(0));
    let a = asked(&run, "place");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0][0], Val::I32(5), "the minted stack");
    assert_eq!(a[0][2], Val::I32(43));
    let into = bytes(&run, a[0][1], a[0][2]);
    let mut want = vec![2u8];
    want.extend(0x1111u64.to_be_bytes());
    want.extend(0x2222u64.to_be_bytes());
    for v in [5.5f64, 65.5, -2.5] {
        want.extend(v.to_le_bytes());
    }
    want.extend([0, 0]);
    assert_eq!(into, want);
    let said = heard_failing(&linked, host(true), bloom_used(0));
    assert_eq!(said, "the items were not dropped: unloaded");
}

/// `for stack in Loot.roll(@table)` rolls the table at the call's place
/// (`amounts.roll-loot`) and hands each stack it holds to the loop, its kind and
/// count read from the engine; a refusal fails the run in words [B7; blocks-1 E2].
#[test]
fn a_rolled_tables_stacks_are_each_handed_on() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on use(player: Player) {
        for stack in Loot.roll(@m:bloom_pick) {
            world.drop(stack, at: block.position.above)
        }
    }
}
",
    );
    let host = rolling_host;
    let run = heard_on(&linked, host(false), bloom_used(0));
    let rolled = asked(&run, "roll-loot");
    assert_eq!(rolled.len(), 1);
    let text = |p: Val, n: Val| String::from_utf8(bytes(&run, p, n)).unwrap();
    assert_eq!(text(rolled[0][0], rolled[0][1]), "m:bloom_pick");
    let site = text(rolled[0][2], rolled[0][3]);
    assert!(site.starts_with("Bloom@"), "the call's place: {site}");
    let placed: Vec<Val> = asked(&run, "place").into_iter().map(|a| a[0]).collect();
    assert_eq!(placed, [Val::I32(5), Val::I32(6)], "each stack, in turn");
    let said = heard_failing(&linked, host(true), bloom_used(0));
    assert!(said.contains("no such loot table"), "{said}");
}

/// A bloom's host whose loot table rolls two stacks, held as 5 and 6 (each 3 of
/// `m:petal`), or refuses (`unknown-kind`); a stack put on the ground is taken.
fn rolling_host(refuse: bool) -> Scripted {
    let mut h = bloom_host(0);
    // `result<list<held>, amount-error>`, its payload at 8 (`not-enough`
    // carries a u64): two stacks, held as 5 and 6.
    h.on("manifold:item/amounts#roll-loot", move |cx, args| {
        let rp = args[4].i32() as u32;
        if refuse {
            // `unknown-kind`.
            cx.u8(rp, 1);
            cx.u8(rp + 8, 2);
        } else {
            let held = cx.alloc(&[5, 0, 0, 0, 6, 0, 0, 0]);
            cx.u8(rp, 0);
            cx.u32(rp + 8, held);
            cx.u32(rp + 12, 2);
        }
        Ok(vec![])
    });
    h.on("manifold:item/amounts#held-kind", |cx, args| {
        let rp = args[1].i32() as u32;
        let kind = cx.alloc(b"m:petal");
        cx.u8(rp, 0);
        cx.u32(rp + 8, kind);
        cx.u32(rp + 12, 7);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#held-value", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 3);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#place", |cx, args| {
        cx.u8(args[3].i32() as u32, 0);
        Ok(vec![])
    });
    h
}

/// `let drops = Loot.roll(@table)` keeps the roll's stacks in a local list [B7, A6]:
/// the table is rolled once, at the call's place; an item is read where it is
/// (`drops[1]`), `remove(at:)` takes one out to hand on, and a loop over what is
/// left hands on the rest in order. A function given the list hands it on too.
#[test]
fn a_kept_roll_hands_on_each_of_its_stacks() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    fn scatter(drops: [ItemStack]) {
        for stack in drops {
            world.drop(stack, at: block.position)
        }
    }

    on use(player: Player) {
        var drops = Loot.roll(@m:bloom_pick)
        if let second = drops[1] {
            if second.count == 3 {
                if let last = drops.remove(at: 1) {
                    world.drop(last, at: block.position.above)
                }
            }
        }
        scatter(drops)
    }
}
",
    );
    let run = heard_on(&linked, rolling_host(false), bloom_used(0));
    let rolled = asked(&run, "roll-loot");
    assert_eq!(rolled.len(), 1, "one roll");
    let text = |p: Val, n: Val| String::from_utf8(bytes(&run, p, n)).unwrap();
    assert_eq!(text(rolled[0][0], rolled[0][1]), "m:bloom_pick");
    let placed: Vec<Val> = asked(&run, "place").into_iter().map(|a| a[0]).collect();
    assert_eq!(
        placed,
        [Val::I32(6), Val::I32(5)],
        "the one taken out, then the rest"
    );
}

/// A block's `needs` keeps a component of the mod on its cell [B3; blocks-1b]: the
/// run reads its record (`world-edit.component-at`, the part's starting values when
/// the cell has none), the block calls the component's function, and the record is
/// written back (`set-component`, as the mod) when it changed; a run that changes
/// nothing writes nothing.
#[test]
fn a_component_kept_on_a_cell_is_read_and_written_back() {
    let linked = bloom_mod(
        "component Jar {
    var count = 0

    pub fn add(n: int) {
        count += n
    }
}

block Bloom {
    let grow_time = 8min
    needs jar: Jar

    on use(player: Player) {
        jar.add(block.stage)
    }
}
",
    );
    // The jar's record: none, or `count` as a zigzag varint.
    let host = |stage: u32, record: Option<Vec<u8>>| {
        let mut h = bloom_host(stage);
        h.on("manifold:world/world-edit#component-at", move |cx, args| {
            let rp = args[7].i32() as u32;
            assert_eq!(cx.text(args[5], args[6]), "m:jar");
            cx.u8(rp, 0);
            match &record {
                Some(bytes) => {
                    let at = cx.alloc(bytes);
                    cx.u8(rp + 4, 1);
                    cx.u32(rp + 8, at);
                    cx.u32(rp + 12, bytes.len() as u32);
                }
                None => cx.u8(rp + 4, 0),
            }
            Ok(vec![])
        });
        h.on("manifold:world/world-edit#set-component", |cx, args| {
            cx.u8(args[13].i32() as u32, 0);
            Ok(vec![])
        });
        h
    };
    let written = |run: &Machine<'_, Scripted>| -> Vec<Vec<u8>> {
        asked(run, "set-component")
            .into_iter()
            .map(|a| bytes(run, a[11], a[12]))
            .collect()
    };
    // No record yet: the jar starts at 0, and the use adds the stage (2).
    let run = heard_on(&linked, host(2, None), bloom_used(2));
    assert_eq!(written(&run), [vec![4u8]]);
    let a = &asked(&run, "set-component")[0];
    assert_eq!(
        [a[6], a[7], a[8]],
        [Val::I32(5), Val::I32(64), Val::I32(-3)],
        "the run's own cell"
    );
    // A record of 5: 5 + 3.
    let run = heard_on(&linked, host(3, Some(vec![10])), bloom_used(3));
    assert_eq!(written(&run), [vec![16u8]]);
    // Adding 0 changes nothing: nothing is written.
    let run = heard_on(&linked, host(0, Some(vec![10])), bloom_used(0));
    assert!(written(&run).is_empty());
}

/// `world.block_at(p, as: @kind)` reads the cell and its type: none for another
/// type; a property of it through the type's slot, found once [B6; blocks-1].
#[test]
fn a_block_read_as_a_type_reads_its_properties_through_the_types_slot() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        let above = world.block_at(block.position.above, as: @m:bloom) ?? return
        let again = world.block_at(block.position.above, as: @m:bloom) ?? return
        if above.stage > 2 && again.stage == 3 {
            block.stage = 4
        }
    }
}
",
    );
    // The cell above holds a bloom at stage 3 (or water); the bloom's own, stage 1.
    let host = |water_above: bool| {
        let mut h = bloom_host(1);
        h.on("manifold:world/world-edit#block-at", move |cx, args| {
            let rp = args[5].i32() as u32;
            let above = args[3].i32() == 65;
            cx.u8(rp, 0);
            cx.u32(rp + 4, if above { 1003 } else { 1001 });
            Ok(vec![])
        });
        h.on("manifold:world/block-values#type-of", move |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            let water = water_above && args[0].i32() == 1003;
            cx.u32(rp + 4, if water { WATER } else { BLOOM });
            Ok(vec![])
        });
        h
    };
    let run = heard_on(&linked, host(false), bloom_timer(1));
    assert_eq!(set(&run).len(), 1, "stage 3 above: grown");
    // Two reads of the type's `stage` ask its slot once, by the bloom's id; the
    // write asks the run's own block's.
    let slots = asked(&run, "prop-slot");
    assert_eq!(slots.len(), 2, "{slots:?}");
    assert!(slots.iter().all(|a| a[0] == Val::I32(BLOOM as i32)));
    let run = heard_on(&linked, host(true), bloom_timer(1));
    assert!(set(&run).is_empty(), "water above: none");
    assert!(asked(&run, "prop").is_empty());
}

/// A timer's cells each run in a nested run of their own, marked as parts when it
/// commits, after the record's own run is closed and the parts marked from 0, so a
/// failed cell is undone and said alone (D06); the record is handled after them
/// [dec:962-966; blocks-1].
#[test]
fn a_timers_cells_each_run_alone() {
    let linked = bloom_handlers();
    let event = [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(3),
        cell_bytes([5, 64, -3]),
        varint(1002),
        cell_bytes([6, 64, -3]),
        varint(1002),
        cell_bytes([7, 64, -3]),
        varint(1002),
    ]
    .concat();
    let run = heard(&linked, 2, event);
    let marked: Vec<i32> = asked(&run, "handled-parts")
        .iter()
        .map(|a| a[0].i32())
        .collect();
    assert_eq!(marked, [0, 1, 2, 3]);
    assert_eq!(set(&run).len(), 3);
    // The record's run, closed; three cells' runs; the run that marks it handled.
    assert_eq!(
        run.host.journal,
        [
            "begin", "commit", "begin", "commit", "begin", "commit", "begin", "commit", "begin",
            "commit"
        ]
    );
    assert_eq!(asked(&run, "handled").len(), 1);
}

/// A cell in a record in the world `(hi, lo)`.
fn cell_in(world: (u64, u64), pos: [i32; 3]) -> Vec<u8> {
    let mut out = [&world.0.to_be_bytes()[..], &world.1.to_be_bytes()[..]].concat();
    for v in pos {
        out.extend(varint(((v << 1) ^ (v >> 31)) as u32 as u64));
    }
    out
}

/// The bloom's timer record with two cells in the test's world and one in world
/// (1, 7), heard where `sun-of` says night (`night`) or day.
fn bloom_in_two_worlds(night: bool) -> Machine<'static, Scripted> {
    let linked: &'static patina_manifold::Linked = Box::leak(Box::new(bloom_handlers()));
    let event = [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(3),
        cell_bytes([5, 64, -3]),
        varint(1002),
        cell_bytes([6, 64, -3]),
        varint(1002),
        cell_in((1, 7), [5, 64, -3]),
        varint(1002),
    ]
    .concat();
    let mut h = bloom_host(2);
    h.on("manifold:world/world-time#sun-of", move |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 8, u8::from(night));
        Ok(vec![])
    });
    let records = [varint(1), varint(1), event].concat();
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[0].i32() as u32;
        let at = cx.alloc(&records);
        cx.u32(rp, at);
        cx.u32(rp + 4, records.len() as u32);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    run.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)])
        .unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    run
}

/// The engine note of B4: a timer whose code opens with a check that reads only the
/// world (`if !world.clock.is_night { return }`) has it asked once for each world
/// its record's cells are in, not once for each cell. By day no cell's code runs:
/// nothing is asked of a block, and each cell is still its own part.
#[test]
fn a_world_check_is_asked_once_for_each_world_in_a_record() {
    let linked = bloom_handlers();
    let names: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert!(
        names.contains(&"Bloom.every ~grow_time#check"),
        "the check is a function of its own: {names:?}"
    );
    let day = bloom_in_two_worlds(false);
    let worlds: Vec<(i64, i64)> = asked(&day, "sun-of")
        .iter()
        .map(|a| (a[0].i64(), a[1].i64()))
        .collect();
    assert_eq!(worlds, [(0x1111, 0x2222), (1, 7)], "once for each world");
    assert!(set(&day).is_empty(), "nothing grows by day");
    assert!(asked(&day, "count-near").is_empty(), "no cell's code ran");
    let marked: Vec<i32> = asked(&day, "handled-parts")
        .iter()
        .map(|a| a[0].i32())
        .collect();
    assert_eq!(marked, [0, 1, 2, 3], "each cell still its own part");
    // At night every cell's code runs, and reads the check again itself.
    let night = bloom_in_two_worlds(true);
    assert_eq!(set(&night).len(), 3);
    assert_eq!(asked(&night, "sun-of").len(), 2 + 3);
}

/// Block-timer guards (owner, 2026-12-05): where the check returns, the block
/// system holds the timer in that world (`block-ticks.pause-in`), once for each
/// world the record asked it in; where it goes on, nothing is held.
#[test]
fn a_world_check_holds_the_timer_in_a_world_where_it_returns() {
    let day = bloom_in_two_worlds(false);
    let held: Vec<(String, i64, i64)> = asked(&day, "pause-in")
        .iter()
        .map(|a| (text_at(&day, a[0], a[1]), a[2].i64(), a[3].i64()))
        .collect();
    let name = "Bloom.every ~grow_time".to_string();
    assert_eq!(
        held,
        [(name.clone(), 0x1111, 0x2222), (name, 1, 7)],
        "held in each world where it returned, by the timer's name"
    );
    let night = bloom_in_two_worlds(true);
    assert!(
        asked(&night, "pause-in").is_empty(),
        "nothing held at night"
    );
    assert!(asked(&night, "resume-in").is_empty());
}

/// The text a run handed the host at `(ptr, len)`.
fn text_at(run: &Machine<'_, Scripted>, ptr: Val, len: Val) -> String {
    String::from_utf8_lossy(
        run.mem
            .read(ptr.i32() as u32, len.i32() as u32)
            .unwrap_or(&[]),
    )
    .into_owned()
}

/// Every host kind the mod's handlers declare, together.
fn host_kinds(linked: &patina_manifold::Linked) -> u128 {
    let backend = engine::backend().expect("an engine");
    let shape = &backend
        .bundle
        .schemas
        .payloads
        .get("mod-declarations")
        .expect("the payload")
        .shape;
    let decls = patina_host::value::decode(
        &backend.bundle.schemas,
        shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode");
    let field = |v: &patina_host::Value, name: &str| -> patina_host::Value {
        let v = match v {
            patina_host::Value::Option(Some(inner)) => inner.as_ref(),
            v => v,
        };
        v.field(name)
            .unwrap_or_else(|| panic!("no `{name}`"))
            .clone()
    };
    let patina_host::Value::List(handlers) = field(&field(&decls, "script"), "handlers") else {
        panic!("a list of handlers")
    };
    handlers
        .iter()
        .map(|h| match field(h, "kinds") {
            patina_host::Value::Uint(k) => u128::from(k),
            other => panic!("kinds: {other:?}"),
        })
        .fold(0, |a, k| a | k)
}

/// The bloom's held timer would have run in world (1, 7) (`BlockTimerHeld`, 34),
/// heard where `sun-of` says night (`night`) or day.
fn bloom_held_in(night: bool) -> Machine<'static, Scripted> {
    let linked: &'static patina_manifold::Linked = Box::leak(Box::new(bloom_handlers()));
    let event = [
        varint(34),
        text_bytes(TIMER_KEY),
        1u64.to_be_bytes().to_vec(),
        7u64.to_be_bytes().to_vec(),
    ]
    .concat();
    let mut h = bloom_host(2);
    h.on("manifold:world/world-time#sun-of", move |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 8, u8::from(night));
        Ok(vec![])
    });
    let records = [varint(1), varint(1), event].concat();
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[0].i32() as u32;
        let at = cx.alloc(&records);
        cx.u32(rp, at);
        cx.u32(rp + 4, records.len() as u32);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    run.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)])
        .unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    run
}

/// A held timer's mod is asked its check again in the world the engine names,
/// reading no block there: once it goes on, the timer runs there again
/// (`block-ticks.resume-in`); while it still returns, it stays held. No cell's
/// code runs either way.
#[test]
fn a_held_timer_runs_again_once_its_check_goes_on() {
    let night = bloom_held_in(true);
    let worlds: Vec<(i64, i64)> = asked(&night, "sun-of")
        .iter()
        .map(|a| (a[0].i64(), a[1].i64()))
        .collect();
    assert_eq!(worlds, [(1, 7)], "asked once, in the held world");
    let resumed: Vec<(String, i64, i64)> = asked(&night, "resume-in")
        .iter()
        .map(|a| (text_at(&night, a[0], a[1]), a[2].i64(), a[3].i64()))
        .collect();
    assert_eq!(resumed, [("Bloom.every ~grow_time".to_string(), 1, 7)]);
    assert!(asked(&night, "block-at").is_empty(), "no block is read");
    assert!(set(&night).is_empty(), "no cell's code runs");
    let day = bloom_held_in(false);
    assert_eq!(asked(&day, "sun-of").len(), 1);
    assert!(asked(&day, "resume-in").is_empty(), "still held by day");
    assert!(asked(&day, "pause-in").is_empty());
}

/// The block system hears the held timers' records (host bit 34) only when a
/// timer has a check the engine can hold; a range timer keeps a due per block and
/// is asked for each record instead, and an engine without block-timer guards
/// holds nothing.
#[test]
fn only_a_checked_timer_that_is_not_a_range_is_held() {
    let heard = |src: &str| {
        let linked = bloom_mod(src);
        let imports: Vec<&str> = linked.pir.imports.iter().map(|i| i.name.as_str()).collect();
        let held = host_kinds(&linked) & (1 << 34) != 0;
        (
            held,
            imports.contains(&"pause-in"),
            imports.contains(&"resume-in"),
        )
    };
    assert_eq!(heard(BLOOM_HANDLERS), (true, true, true));
    let range = BLOOM_HANDLERS.replace("on every ~grow_time", "on every 4min..8min");
    assert_eq!(heard(&range), (false, false, false), "a range timer");
    let unchecked = BLOOM_HANDLERS.replace(
        "if !world.clock.is_night { return }
",
        "",
    );
    assert_eq!(heard(&unchecked), (false, false, false), "no check");
}

/// What counts as a check that reads only the world: the code's first statement, an
/// `if` that only returns, reading the world's own values, values written out and
/// comparisons. Anything else opens the code as before, with no check made.
#[test]
fn only_an_opening_check_of_the_world_is_made_a_check() {
    let made = |body: &str| {
        let src = format!(
            "block Bloom {{\n    let grow_time = 8min\n\n    on every ~grow_time {{\n{body}\n        if block.stage < 4 {{ block.stage += 1 }}\n    }}\n}}\n"
        );
        bloom_mod(&src)
            .pir
            .functions
            .iter()
            .any(|f| f.name.ends_with("#check"))
    };
    for body in [
        "        if !world.clock.is_night { return }",
        "        if world.clock.is_night == false || world.clock.day < 2 { return }",
        "        if world.clock.day_length < 1min { return }",
    ] {
        assert!(made(body), "a check: {body}");
    }
    for body in [
        // Not the first statement.
        "        let s = block.stage\n        if !world.clock.is_night { return }",
        // It reads the block, a setting, or draws.
        "        if block.stage == 4 { return }",
        "        if grow_time < 1min { return }",
        "        if random(in: 1..2) == 1 { return }",
        "        if !block.near(@m:water, within: 4) { return }",
        // It does more than return, or has an `else`.
        "        if !world.clock.is_night { block.stage = 0\n            return }",
        "        if !world.clock.is_night { return } else { block.stage = 1 }",
    ] {
        assert!(!made(body), "no check: {body}");
    }
}

/// A use is one part: its record runs as before, with no parts marked.
#[test]
fn a_use_is_one_run_with_no_parts() {
    let linked = bloom_handlers();
    let run = heard(&linked, 4, bloom_used(4));
    assert!(asked(&run, "handled-parts").is_empty());
    assert_eq!(run.host.journal, ["begin", "commit"]);
}

/// The bloom's host, answering `player-by-peer` for peer 9: lasting id
/// 0x0A…/0x0B…, body 70 (lasting id 700).
fn bloom_host_with_player() -> Scripted {
    let mut h = bloom_host(0);
    // `result<option<player-entry>, query-error>`: the entry at 16.
    h.on("manifold:entity/entity#player-by-peer", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        let here = args[0].i64() == 9;
        cx.u8(rp + 8, u8::from(here));
        if here {
            cx.u64(rp + 16, 9);
            cx.u64(rp + 24, 0x0A0A_0A0A_0A0A_0A0A);
            cx.u64(rp + 32, 0x0B0B_0B0B_0B0B_0B0B);
            cx.u8(rp + 40, 1);
            cx.u64(rp + 48, 70);
            cx.u64(rp + 56, 700);
        }
        Ok(vec![])
    });
    h.on("manifold:entity/entity#asset-key", |cx, args| {
        let rp = args[3].i32() as u32;
        let key: &[u8] = match args[2].i32() as u32 {
            BLOOM => b"m:bloom",
            _ => b"m:water",
        };
        let at = cx.alloc(key);
        cx.u8(rp, 0);
        cx.u8(rp + 4, 1);
        cx.u32(rp + 8, at);
        cx.u32(rp + 12, key.len() as u32);
        Ok(vec![])
    });
    h
}

/// `by`: `Some(Player { peer: 9, player, body: 70 })`.
fn by_player() -> Vec<u8> {
    [vec![1], varint(0), varint(9), vec![0xAB; 16], varint(70)].concat()
}

/// A block's `on placed`, `on broken` and `on neighbour_changed` run on the cell
/// the engine names, with their values: who did it (`Player?`), and a neighbour's
/// place and types; a run a player caused acts as them [B1, B3; blocks-1].
#[test]
fn a_blocks_placement_break_and_neighbour_run_its_handlers() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on placed(by: Player?) {
        if let who = by {
            world.set_block(block.position.above, to: @m:bloom) ?? return
        }
    }

    on broken(by: Player?) {
        if block.stage == 3 {
            world.set_block(block.position, to: @m:water) ?? return
        }
    }

    on neighbour_changed(at: BlockPos, was: Block, now: Block) {
        if now == @m:water && at.y < block.position.y { block.stage = 4 }
    }
}
",
    );
    // 27, `Placed { old: 0, by }`: the player's run sets the cell above as them.
    let placed = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1000),
        varint(0),
        varint(0),
        by_player(),
    ]
    .concat();
    let run = heard_on(&linked, bloom_host_with_player(), placed);
    let a = asked(&run, "set-block");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0][0], Val::I32(0), "as the player");
    assert_eq!(a[0][1], Val::I64(9));
    // An entity's placement names nobody: no edit.
    let by_entity = [vec![1], varint(1), varint(44)].concat();
    let placed = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1000),
        varint(0),
        varint(0),
        by_entity,
    ]
    .concat();
    let run = heard_on(&linked, bloom_host_with_player(), placed);
    assert!(asked(&run, "set-block").is_empty());
    // 27, `Broken { new: 0, by: none }` of a bloom at stage 3: it reads as it was,
    // and its edit acts as the mod.
    let broken = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1003),
        varint(1),
        varint(0),
        vec![0],
    ]
    .concat();
    let run = heard_on(&linked, bloom_host_with_player(), broken);
    let a = asked(&run, "set-block");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0][0], Val::I32(1), "as the mod");
    assert_eq!(a[0][6..9], [Val::I32(5), Val::I32(64), Val::I32(-3)]);
    // 27, `NeighbourChanged { neighbour: below, old: bloom, new: water, by: none
    // }`: grown to 4.
    let zig = |v: i32| varint(((v << 1) ^ (v >> 31)) as u32 as u64);
    let neighbour = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1001),
        varint(2),
        zig(5),
        zig(63),
        zig(-3),
        varint(1000),
        varint(2000),
        vec![0],
    ]
    .concat();
    let mut h = bloom_host_with_player();
    h.on("manifold:world/block-values#type-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, if args[0].i32() == 2000 { WATER } else { BLOOM });
        Ok(vec![])
    });
    let run = heard_on(&linked, h, neighbour);
    assert_eq!(set(&run).len(), 1, "water below: grown");
    // The type's kinds, declared: placed 1, broken 2, neighbour changed 4.
    let backend = engine::backend().expect("an engine");
    let shape = &backend
        .bundle
        .schemas
        .payloads
        .get("mod-declarations")
        .expect("the payload")
        .shape;
    let decls = patina_host::value::decode(
        &backend.bundle.schemas,
        shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode");
    let field = |v: &patina_host::Value, name: &str| -> patina_host::Value {
        let v = match v {
            patina_host::Value::Option(Some(inner)) => inner.as_ref(),
            v => v,
        };
        v.field(name)
            .unwrap_or_else(|| panic!("no `{name}`"))
            .clone()
    };
    let events = field(&field(&decls, "script"), "block_events");
    let patina_host::Value::List(events) = events else {
        panic!("a list: {events:?}")
    };
    assert_eq!(events.len(), 1);
    assert_eq!(field(&events[0], "kinds"), patina_host::Value::Uint(7));
}

/// Coins a block-held component keeps are cells of the block's, in the engine's
/// item cells on it [B3]: a run puts into the run's own cell
/// (`amounts.put-into-block`, the cell's world and place, the component's key and
/// the var's name), and the `on broken` of the block that stood there takes from
/// what it held (`take-from-block`, broken). The record keeps the rest, never the
/// coins.
#[test]
fn coins_a_block_keeps_are_its_cells_and_on_broken_takes_what_it_held() {
    let linked = bloom_mod(
        "pub amount Coins

component Jar {
    var count = 0
    var coins: Coins = Coins.zero

    pub fn fill(n: int) {
        coins.merge(Coins.mint(n, reason: \"test\"))
        count += 1
    }

    pub fn spend(n: int) {
        let part = coins.split(n) ?? return
        part.burn(reason: \"spent\")
    }
}

block Bloom {
    let grow_time = 8min
    needs jar: Jar

    on use(player: Player) {
        jar.fill(block.stage)
    }

    on broken(by: Player?) {
        jar.spend(1)
    }
}
",
    );
    let host = |stage: u32| {
        let mut h = bloom_host_with_player();
        h.on("manifold:world/world-edit#block-at", move |cx, args| {
            let rp = args[5].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 4, 1000 + stage);
            Ok(vec![])
        });
        h.on("manifold:world/world-edit#component-at", |cx, args| {
            let rp = args[7].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 4, 0);
            Ok(vec![])
        });
        // The record the broken block kept: none.
        h.on(
            "manifold:world/world-edit#broken-component-at",
            |cx, args| {
                let rp = args[7].i32() as u32;
                cx.u8(rp, 0);
                cx.u8(rp + 4, 0);
                Ok(vec![])
            },
        );
        h.on("manifold:world/world-edit#set-component", |cx, args| {
            cx.u8(args[13].i32() as u32, 0);
            Ok(vec![])
        });
        // `result<held, amount-error>`: the held value at 8.
        h.on("manifold:item/amounts#mint", |cx, args| {
            let rp = args[5].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 8, 41);
            Ok(vec![])
        });
        h.on("manifold:item/amounts#put-into-block", |cx, args| {
            cx.u8(args[11].i32() as u32, 0);
            Ok(vec![])
        });
        h.on("manifold:item/amounts#take-from-block", |cx, args| {
            let rp = args[12].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 8, 42);
            Ok(vec![])
        });
        h.on("manifold:item/amounts#burn", |cx, args| {
            cx.u8(args[3].i32() as u32, 0);
            Ok(vec![])
        });
        h
    };
    // A use: the minted coins go into the run's own cell, under the jar's key and
    // the var's name; the record keeps the count alone.
    let run = heard_on(&linked, host(2), bloom_used(2));
    let put = asked(&run, "put-into-block");
    assert_eq!(put.len(), 1, "{:?}", run.host.log);
    let a = &put[0];
    assert_eq!(a[0], Val::I32(41), "the minted coins");
    assert_eq!(
        a[1..6],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3)
        ],
        "the run's own cell"
    );
    assert_eq!(String::from_utf8(bytes(&run, a[6], a[7])).unwrap(), "m:jar");
    assert_eq!(String::from_utf8(bytes(&run, a[8], a[9])).unwrap(), "coins");
    assert_eq!(a[10], Val::I32(0), "a standing block's");
    let written: Vec<Vec<u8>> = asked(&run, "set-component")
        .into_iter()
        .map(|a| bytes(&run, a[11], a[12]))
        .collect();
    assert_eq!(written, [vec![2u8]], "the count, 1; no coins in the record");
    assert!(
        asked(&run, "put").is_empty(),
        "nothing put into an entity's cell"
    );
    // `Broken { new: 0, by: none }`: the run takes from what the block held, and
    // writes no record.
    let broken = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1003),
        varint(1),
        varint(0),
        vec![0],
    ]
    .concat();
    let run = heard_on(&linked, host(0), broken);
    let take = asked(&run, "take-from-block");
    assert_eq!(take.len(), 1, "{:?}", run.host.log);
    let a = &take[0];
    assert_eq!(String::from_utf8(bytes(&run, a[5], a[6])).unwrap(), "m:jar");
    assert_eq!(String::from_utf8(bytes(&run, a[7], a[8])).unwrap(), "coins");
    assert_eq!(a[9], Val::I32(1), "what the broken block held");
    assert_eq!([a[10], a[11]], [Val::I32(1), Val::I64(1)], "some(1)");
    assert_eq!(asked(&run, "burn").len(), 1);
    assert!(asked(&run, "set-component").is_empty());
}

/// B3, the owner's decision (2026-12-04): the `on broken` of a block reads what it
/// needs as it was when the block broke, from the record the engine keeps for that
/// run (`world-edit.broken-component-at`), not the cell's, which went with it. A
/// var read there (`count`, 4) is the one the block kept.
#[test]
fn on_broken_reads_the_record_the_block_kept_when_it_broke() {
    let linked = bloom_mod(
        "pub amount Coins

component Jar {
    var count = 0
    var coins: Coins = Coins.zero

    pub fn fill(n: int) {
        coins.merge(Coins.mint(n, reason: \"test\"))
        count += 1
    }

    pub fn spend_count() {
        let part = coins.split(count) ?? return
        part.burn(reason: \"spent\")
    }
}

block Bloom {
    let grow_time = 8min
    needs jar: Jar

    on use(player: Player) {
        jar.fill(block.stage)
    }

    on broken(by: Player?) {
        jar.spend_count()
    }
}
",
    );
    let mut h = bloom_host_with_player();
    h.on("manifold:world/world-edit#block-at", |cx, args| {
        let rp = args[5].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 1000);
        Ok(vec![])
    });
    h.on("manifold:world/world-edit#component-at", |cx, args| {
        let rp = args[7].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 4, 0);
        Ok(vec![])
    });
    // The record the block kept: `count` 4 (zigzag 8).
    h.on(
        "manifold:world/world-edit#broken-component-at",
        |cx, args| {
            let rp = args[7].i32() as u32;
            let at = cx.alloc(&[8u8]);
            cx.u8(rp, 0);
            cx.u8(rp + 4, 1);
            cx.u32(rp + 8, at);
            cx.u32(rp + 12, 1);
            Ok(vec![])
        },
    );
    h.on("manifold:item/amounts#take-from-block", |cx, args| {
        let rp = args[12].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 8, 42);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#burn", |cx, args| {
        cx.u8(args[3].i32() as u32, 0);
        Ok(vec![])
    });
    let broken = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1003),
        varint(1),
        varint(0),
        vec![0],
    ]
    .concat();
    let run = heard_on(&linked, h, broken);
    let read = asked(&run, "broken-component-at");
    assert_eq!(read.len(), 1, "{:?}", run.host.log);
    let a = &read[0];
    assert_eq!(
        a[0..5],
        [
            Val::I64(0x1111),
            Val::I64(0x2222),
            Val::I32(5),
            Val::I32(64),
            Val::I32(-3)
        ],
        "the cell it stood at"
    );
    assert_eq!(String::from_utf8(bytes(&run, a[5], a[6])).unwrap(), "m:jar");
    assert!(
        asked(&run, "component-at").is_empty(),
        "not the cell's record: {:?}",
        run.host.log
    );
    let take = asked(&run, "take-from-block");
    assert_eq!(take.len(), 1, "{:?}", run.host.log);
    assert_eq!(take[0][9], Val::I32(1), "what the broken block held");
    assert_eq!(
        [take[0][10], take[0][11]],
        [Val::I32(1), Val::I64(4)],
        "the count it kept"
    );
    assert!(
        asked(&run, "set-component").is_empty(),
        "nothing written back"
    );
}

/// The bloom, as a chest: its definition names the layout of the container its
/// cell holds.
const BLOOM_CHEST_DEF: &str = r#"Block(
    name: "m:bloom",
    properties: [(name: "stage", kind: Int(min: 0, max: 4), default: 0)],
    traits: { "manifold:usable": true, "manifold:container_layout": "base:chest" },
)"#;

const BLOOM_CHEST: &str = "block Bloom {
    needs storage: Inventory

    on use(player: Player) {
        if storage.count(@m:petal) > 0 {
            storage.drop_all()
        }
    }

    on broken(by: Player?) {
        storage.drop_all()
    }
}
";

/// A block that needs an `Inventory` names the container its cell holds [B3; the
/// owner's decision, 2026-12-04]: its code reads and empties the block's
/// container through the engine's block forms (`block-count`,
/// `drop-all-from-block`), on the run's own cell; in its `on broken`, what the
/// block held when it broke (`broken`).
#[test]
fn a_blocks_inventory_is_the_container_its_cell_holds() {
    let built = bloom_built(BLOOM_CHEST, BLOOM_CHEST_DEF);
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = built.linked.expect("it links");
    let host = || {
        let mut h = bloom_host_with_player();
        // `result<u64, amount-error>`: the count at 8.
        h.on("manifold:item/amounts#block-count", |cx, args| {
            let rp = args[8].i32() as u32;
            cx.u8(rp, 0);
            cx.u64(rp + 8, 3);
            Ok(vec![])
        });
        // `result<u32, amount-error>`: the stacks laid down at 8.
        h.on("manifold:item/amounts#drop-all-from-block", |cx, args| {
            let rp = args[6].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + 8, 2);
            Ok(vec![])
        });
        h
    };
    let cell = [
        Val::I64(0x1111),
        Val::I64(0x2222),
        Val::I32(5),
        Val::I32(64),
        Val::I32(-3),
    ];
    // A use: the standing block's container, counted then emptied.
    let run = heard_on(&linked, host(), bloom_used(2));
    let count = asked(&run, "block-count");
    assert_eq!(count.len(), 1, "{:?}", run.host.log);
    assert_eq!(count[0][..5], cell, "the run's own cell");
    assert_eq!(count[0][5], Val::I32(0), "a standing block's");
    assert_eq!(
        String::from_utf8(bytes(&run, count[0][6], count[0][7])).unwrap(),
        "m:petal"
    );
    let dropped = asked(&run, "drop-all-from-block");
    assert_eq!(dropped.len(), 1, "{:?}", run.host.log);
    assert_eq!(dropped[0][..6], [&cell[..], &[Val::I32(0)]].concat()[..]);
    // `Broken { new: 0, by: none }`: what the block held when it broke.
    let broken = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1003),
        varint(1),
        varint(0),
        vec![0],
    ]
    .concat();
    let run = heard_on(&linked, host(), broken);
    let dropped = asked(&run, "drop-all-from-block");
    assert_eq!(dropped.len(), 1, "{:?}", run.host.log);
    assert_eq!(dropped[0][..5], cell);
    assert_eq!(dropped[0][5], Val::I32(1), "what the broken block held");
    assert!(asked(&run, "block-count").is_empty());
}

/// A block that needs an `Inventory` and whose definition names no layout for
/// it is P0629, at the need, naming the trait to add [B3; the owner's decision,
/// 2026-12-04].
#[test]
fn a_blocks_inventory_needs_a_layout_in_its_definition() {
    let built = bloom_built(BLOOM_CHEST, BLOOM_HANDLERS_DEF);
    let errors: Vec<_> = built.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, "P0629", "{errors:#?}");
    assert!(
        format!("{errors:?}").contains("manifold:container_layout"),
        "{errors:#?}"
    );
}

/// One `found-thing` of a cell: a block of type `key` at `at`.
fn found_cell(handle: u64, key: &str, at: [i32; 3]) -> Vec<u8> {
    let mut row = vec![0u8; 88];
    row[..8].copy_from_slice(&handle.to_le_bytes());
    let offer = patina_manifold::blocks::block_offer_id(key);
    row[40..48].copy_from_slice(&offer.to_le_bytes());
    row[48] = 1;
    row[56..64].copy_from_slice(&0x1111u64.to_le_bytes());
    row[64..72].copy_from_slice(&0x2222u64.to_le_bytes());
    for (k, v) in at.iter().enumerate() {
        row[72 + 4 * k..76 + 4 * k].copy_from_slice(&v.to_le_bytes());
    }
    row
}

/// A thing is asked the block it is (`thing.block`, none for an entity), and that
/// block whether it is a belt (`?.Belt`, by its type's offer) and where it is
/// (`.position`, its cell's centre) [X3, X5]. The search finds an entity, a lamp
/// cell and the belt; each block plays a cue at its centre, the belt a second one.
#[test]
fn a_things_block_is_asked_its_type_and_where_it_is() {
    let linked = wide_mod_with(
        "component Keeper {
    on use(player: Player) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            if let cell = thing.block {
                play_cue(@m:tick, at: cell.position)
            }
            if let belt = thing.block?.Belt {
                play_cue(@m:rime, at: belt.position)
            }
        }
    }
}
",
        "sound m:tick
sound m:rime
",
    );
    let mut h = wide_host();
    h.on("manifold:entity/entity#offering-near", |cx, args| {
        let rp = args[1].i32() as u32;
        // An entity first: its lasting form `entity(id)`, case 0.
        let mut rows = vec![0u8; 88];
        rows[..8].copy_from_slice(&50u64.to_le_bytes());
        rows[40..48].copy_from_slice(&123u64.to_le_bytes());
        rows[56..64].copy_from_slice(&5000u64.to_le_bytes());
        rows.extend(found_cell(78, "lights:lamp", [1, 2, -3]));
        rows.extend(found_cell(77, "m:belt", [5, 64, -3]));
        cx.list_at(rp, 0, 4, &rows);
        cx.u32(rp + 8, 3);
        Ok(vec![])
    });
    h.on("manifold:audio/sound-events#emit", |_, _| Ok(vec![]));
    let mut run = Machine::new(&linked.pir, h);
    let mut args = vec![
        Val::I32(0),
        Val::I64(KEEPER.0 as i64),
        Val::I64(KEEPER.1 as i64),
    ];
    args.extend([
        Val::I64(9),
        Val::I64(1),
        Val::I64(2),
        Val::I64(3),
        Val::I64(4),
    ]);
    run.call("Keeper.use", &args).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    // Each cue: its sound, then where (x and y as bits, then z).
    let f = |v: &Val| match v {
        Val::I64(b) => f64::from_bits(*b as u64),
        Val::F64(x) => *x,
        other => panic!("a coordinate {other:?}"),
    };
    let cues: Vec<(String, [f64; 3])> = asked(&run, "emit")
        .iter()
        .map(|a| {
            let name = String::from_utf8(bytes(&run, a[0], a[1])).unwrap();
            (name, [f(&a[5]), f(&a[6]), f(&a[7])])
        })
        .collect();
    assert_eq!(
        cues,
        [
            ("m:tick".to_string(), [1.5, 2.5, -2.5]),
            ("m:tick".to_string(), [5.5, 64.5, -2.5]),
            ("m:rime".to_string(), [5.5, 64.5, -2.5]),
        ],
        "the lamp's centre, then the belt's, then the belt's as a belt; none for the entity"
    );
}

/// What a found block is asked: its type by name, or `.position`; nothing else.
#[test]
fn a_found_block_has_only_its_types_and_position() {
    let backend = engine::backend()
        .expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = Db::new(backend.clone());
    let mut assets = Assets::parse("");
    assets.add_block(
        patina_manifold::block_defs::read("belt.ron", WIDE_BELT_DEF).expect("a definition"),
    );
    db.set_assets(assets);
    db.set_file("scripts/freezable.pta", WIDE_TRAIT.to_string());
    db.set_file("scripts/belt.pta", WIDE_BELT.to_string());
    db.set_file(
        "scripts/keeper.pta",
        "component Keeper {
    on use(player: Player) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            if let b = thing.block {
                let s = b.speed
            }
        }
    }
}
"
        .to_string(),
    );
    let built = db.build("m", &Default::default());
    let d = built
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .expect("an error");
    assert_eq!(d.code, "P0438", "{d:?}");
    assert!(d.message.contains("A block has no `speed`"), "{d:?}");
}

/// Where a thing is, and the entity it is on, in a mod whose things are wide: a
/// thing that is a block is at its cell's centre, and one on an entity at the
/// entity's position (`thing.position`); `thing.entity` is the entity by its
/// lasting id, the engine's `found-lasting::entity`, so it is the keeper itself
/// [X3, X5]. The search finds the keeper (by the search's handle 50, and its
/// lasting id) and a lamp cell: each plays `m:tick` where it is, and the one that is
/// the keeper `m:rime`. The keeper is found again by its id (handle 40) to be read.
#[test]
fn a_wide_things_position_and_entity_are_where_and_what_it_is() {
    let linked = wide_mod_with(
        "component Keeper {
    on use(player: Player) {
        for thing in world.all(Freezable, within: 6m, of: entity.position) {
            play_cue(@m:tick, at: thing.position)
            if thing.entity == entity {
                play_cue(@m:rime, at: thing.position)
            }
        }
    }
}
",
        "sound m:tick
sound m:rime
",
    );
    let mut h = wide_host();
    h.on("manifold:entity/entity#offering-near", |cx, args| {
        let rp = args[1].i32() as u32;
        // The keeper, found as handle 50: its lasting form `entity(id)`, case 0.
        let mut rows = vec![0u8; 88];
        rows[..8].copy_from_slice(&50u64.to_le_bytes());
        rows[40..48].copy_from_slice(&123u64.to_le_bytes());
        rows[56..64].copy_from_slice(&KEEPER.1.to_le_bytes());
        rows.extend(found_cell(78, "lights:lamp", [1, 2, -3]));
        cx.list_at(rp, 0, 4, &rows);
        cx.u32(rp + 8, 2);
        Ok(vec![])
    });
    h.on("manifold:audio/sound-events#emit", |_, _| Ok(vec![]));
    // Only the keeper's own handle has a row: the search's handle (50) is the
    // engine's for the tick, so the entity is found again by its lasting id.
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let handles = args[0].i32() as u32;
        let asked = u64::from_le_bytes(cx.mem.read(handles, 8).unwrap().try_into().unwrap());
        assert_eq!(
            asked, KEEPER.0,
            "the entity read by its handle, not the search's"
        );
        let rp = args[3].i32() as u32;
        let mut rows = Vec::new();
        rows.extend_from_slice(&1u32.to_le_bytes());
        rows.extend_from_slice(&1u32.to_le_bytes());
        rows.extend_from_slice(&[0u8; 16]);
        rows.extend_from_slice(&KEEPER.0.to_le_bytes());
        rows.extend_from_slice(&KEEPER.1.to_le_bytes());
        rows.extend_from_slice(&1u32.to_le_bytes());
        rows.extend_from_slice(&0u32.to_le_bytes());
        rows.extend_from_slice(&0u64.to_le_bytes());
        for c in [5.0f64, 64.0, 0.0] {
            rows.extend_from_slice(&c.to_le_bytes());
        }
        rows.extend_from_slice(&[0u8; 8]);
        cx.list_at(rp, 0, 4, &rows);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    let mut args = vec![
        Val::I32(0),
        Val::I64(KEEPER.0 as i64),
        Val::I64(KEEPER.1 as i64),
    ];
    args.extend([
        Val::I64(9),
        Val::I64(1),
        Val::I64(2),
        Val::I64(3),
        Val::I64(4),
    ]);
    run.call("Keeper.use", &args).unwrap();
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    let f = |v: &Val| match v {
        Val::I64(b) => f64::from_bits(*b as u64),
        Val::F64(x) => *x,
        other => panic!("a coordinate {other:?}"),
    };
    let cues: Vec<(String, [f64; 3])> = asked(&run, "emit")
        .iter()
        .map(|a| {
            let name = String::from_utf8(bytes(&run, a[0], a[1])).unwrap();
            (name, [f(&a[5]), f(&a[6]), f(&a[7])])
        })
        .collect();
    assert_eq!(
        cues,
        [
            ("m:tick".to_string(), [5.0, 64.0, 0.0]),
            ("m:rime".to_string(), [5.0, 64.0, 0.0]),
            ("m:tick".to_string(), [1.5, 2.5, -2.5]),
        ],
        "the keeper where the engine says it is, and as the keeper; the lamp at its centre, not read as an entity"
    );
}

/// `world.count(@kind, in:)` of a type the game lacks (the engine has no id for its
/// key) fails the run in words, rather than counting none: an area is read whole or not
/// at all [TIER-2 A1] (decision-proofs, r6/proofs-1).
#[test]
fn counting_a_type_the_game_lacks_fails_the_run() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on use(player: Player) {
        let n = world.count(@m:water, in: Area.box(block.position, to: block.position.above))
        block.stage = min(max(n, 0), 4)
    }
}
",
    );
    let used = [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1000),
        varint(3),
        varint(9),
        [0x0Au8; 16].to_vec(),
        varint(70),
        varint(700),
    ]
    .concat();
    let mut h = bloom_host(0);
    h.on("manifold:entity/entity#asset-id", |cx, args| {
        let rp = args[4].i32() as u32;
        let id = match cx.text(args[2], args[3]).as_str() {
            "m:bloom" => Some(BLOOM),
            _ => None,
        };
        cx.u8(rp, 0);
        cx.u8(rp + 4, u8::from(id.is_some()));
        cx.u32(rp + 8, id.unwrap_or(0));
        Ok(vec![])
    });
    let words = heard_failing(&linked, h, used);
    assert!(
        words.contains("the game has no block of the type `count` names"),
        "{words}"
    );
}
