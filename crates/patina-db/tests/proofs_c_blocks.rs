//! Proofs of decided block rules that no test named yet (`docs/decisions.md`,
//! Blocks; `docs/decision-proofs.md`, "Untested"). Each test names the rule it
//! proves. The scripted runs lower a block's glue with the real host's WIT and run
//! it in the interpreter, as `blocks_backend.rs` does: the bloom is type 7, a value
//! is 1000 + stage, water is type 21. Against Manifold's real host bundle; without an
//! engine it fails (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_interp::scripted::Scripted;
use patina_interp::{Machine, Trap, Val};
use patina_manifold::Backend;
use patina_sema::Assets;
use review_backend_support::{at, backend, declared, items, linked, without};

const BLOOM: u32 = 7;
const WATER: u32 = 21;

const BLOOM_DEF: &str = r#"Block(
    name: "m:bloom",
    properties: [(name: "stage", kind: Int(min: 0, max: 4), default: 0)],
    traits: { "manifold:usable": true },
)"#;
const TIMER_KEY: &str = "m:Bloom.every ~grow_time";

fn engine() -> Arc<Backend> {
    backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/")
}

/// The build of the mod `m` of the bloom script `src` on `backend`.
fn bloom_built_on(backend: &Arc<Backend>, src: &str) -> patina_db::Build {
    let mut db = Db::new(Arc::clone(backend));
    let mut assets = Assets::parse("block m:water\nitem m:petal\n");
    assets.add_block(
        patina_manifold::block_defs::read("bloom.ron", BLOOM_DEF).expect("a definition"),
    );
    db.set_assets(assets);
    db.set_file("scripts/bloom.pta", src.to_string());
    db.build("m", &Default::default())
}

fn bloom_mod_on(backend: &Arc<Backend>, src: &str) -> patina_manifold::Linked {
    linked(bloom_built_on(backend, src))
}

fn bloom_mod(src: &str) -> patina_manifold::Linked {
    bloom_mod_on(&engine(), src)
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

/// The engine's answers for the bloom at stage 0, at night.
fn bloom_host() -> Scripted {
    let mut h = Scripted::new();
    h.on("manifold:world/world-edit#block-at", |cx, args| {
        let rp = args[5].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 1000);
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
    h.on("manifold:core/host-events#handled-parts", |_, _| Ok(vec![]));
    h.on("manifold:storage/kind-settings#of", |cx, args| {
        let rp = args[4].i32() as u32;
        let settings = [varint(1), text_bytes("grow_time"), text_bytes("480.0")].concat();
        cx.list_at(rp, 1, 4, &settings);
        Ok(vec![])
    });
    h
}

/// The block system's run over one record on host `h`.
fn run_on(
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
    let out = run.call(patina_manifold::blocks::SYSTEM_BLOCKS_FN, &[Val::I32(1)]);
    assert!(out.is_ok(), "{out:?} {:?}", run.host.failing);
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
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

/// Each `set-block`'s place and value.
fn set(run: &Machine<'_, Scripted>) -> Vec<([Val; 3], Val)> {
    asked(run, "set-block")
        .into_iter()
        .map(|a| ([a[6], a[7], a[8]], a[9]))
        .collect()
}

fn bytes(run: &Machine<'_, Scripted>, ptr: Val, len: Val) -> Vec<u8> {
    run.mem
        .read(ptr.i32() as u32, len.i32() as u32)
        .unwrap()
        .to_vec()
}

/// A timer run of the bloom at (5, 64, -3), at stage 0.
fn bloom_timer() -> Vec<u8> {
    [
        varint(28),
        text_bytes(TIMER_KEY),
        varint(1),
        cell_bytes([5, 64, -3]),
        varint(1000),
    ]
    .concat()
}

/// The bloom at (5, 64, -3) broken by nobody (`Broken { new: 0, by: none }`).
fn bloom_broken() -> Vec<u8> {
    [
        varint(27),
        cell_bytes([5, 64, -3]),
        varint(1003),
        varint(1),
        varint(0),
        vec![0],
    ]
    .concat()
}

// ---- Compiled: what the checker says ------------------------------------------------

/// The errors' codes and the text each points at.
fn said(b: &patina_db::Build, src: &str) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                src[d.range.start as usize..d.range.end as usize].to_string(),
            )
        })
        .collect()
}

/// `world.set_block(spot, to: @kind)` labels its second argument, as every call does
/// after the first: written bare, it is P0315 at the argument [decided under the
/// owner's delegation, 2026-11-15].
#[test]
fn set_block_names_its_second_argument() {
    let backend = engine();
    let bare = "block Bloom {
    on use(player: Player) {
        world.set_block(block.position.above, @m:water) ?? return
    }
}
";
    let b = bloom_built_on(&backend, bare);
    assert_eq!(said(&b, bare), [("P0315", "@m:water".to_string())]);
    let labelled = bare.replace("@m:water", "to: @m:water");
    bloom_mod_on(&backend, &labelled);
}

/// `Area.box(a, to: b)` is labelled after its first corner: unlabelled it is P0315.
/// Where an `Area` is wanted it is written `.box(a, to: b)`, either corner first
/// [B6; areas].
#[test]
fn a_box_is_labelled_after_its_first_corner_and_made_where_an_area_is_wanted() {
    let backend = engine();
    let bare = "component Survey {
    var area: Area? = none

    on use(player: Player) {
        area = Area.box(BlockPos(x: 0, y: 0, z: 0), BlockPos(x: 1, y: 1, z: 1))
    }
}
";
    let b = review_backend_support::build(&backend, &[("survey.pta", bare)]);
    assert_eq!(
        said(&b, bare),
        [("P0315", "BlockPos(x: 1, y: 1, z: 1)".to_string())]
    );
    let wanted = "component Survey {
    var area: Area? = none
    var cells = 0

    fn measure(a: Area) -> int {
        return a.cells.count
    }

    on use(player: Player) {
        let b: Area = .box(BlockPos(x: 3, y: 0, z: 0), to: BlockPos(x: 1, y: 1, z: 1))
        area = b
        cells = measure(.box(BlockPos(x: 1, y: 1, z: 1), to: BlockPos(x: 3, y: 0, z: 0)))
    }
}
";
    linked(review_backend_support::build(
        &backend,
        &[("survey.pta", wanted)],
    ));
}

/// `world.can_edit(at, by: player)` is the mod acting as that player, so the build
/// asks for `build.act-as-player` there (P0445) [decided under the owner's
/// delegation, 2026-12-02]. Asking as the run asks as the player who caused it in a
/// run a player caused (a use), so it asks there too; in a run nobody caused (a
/// timer's) it asks as the mod, which needs nothing [B6; r7/run-actor].
#[test]
fn can_edit_by_a_player_asks_for_act_as_player_where_by_is_written() {
    let backend = engine();
    let manifest = "[package]\nid = \"m\"\n\n[permissions]\nuses = [\"build.state\"]\n";
    let build = |src: &str| {
        let mut db = Db::new(Arc::clone(&backend));
        let mut assets = Assets::parse("block m:water\n");
        assets.add_block(patina_manifold::block_defs::read("bloom.ron", BLOOM_DEF).unwrap());
        db.set_assets(assets);
        db.set_uses(patina_manifold::package::uses_of_mod_toml(manifest));
        db.set_manifest(Some(manifest.to_string()));
        db.set_file("scripts/bloom.pta", src.to_string());
        db.build("m", &Default::default())
    };
    let by = "block Bloom {
    on use(player: Player) {
        if world.can_edit(block.position.above, by: player) {
            block.stage = 1
        }
    }
}
";
    let b = build(by);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert_eq!(errors[0].code, "P0445");
    assert!(
        errors[0].message.contains("`build.act-as-player`"),
        "{}",
        errors[0].message
    );
    assert_eq!(
        &by[errors[0].range.start as usize..errors[0].range.end as usize],
        "world.can_edit(block.position.above, by: player)"
    );
    let as_run = by.replace(", by: player", "");
    let b = build(&as_run);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(
        errors[0]
            .message
            .contains("in a run a player caused (a use, a touch, a gift, a press or a request, a call one starts, or a call from another mod's) acts as that player")
            && errors[0].message.contains("`build.act-as-player`"),
        "asking as a use's run asks as its player: {}",
        errors[0].message
    );
    let timer = as_run.replace("on use(player: Player)", "on every 8s");
    let b = build(&timer);
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(
        errors.is_empty(),
        "asking as a run nobody caused needs nothing: {errors:#?}"
    );
}

/// A `chance:` naming a setting stays fixed at load: the engine is told the number,
/// where an interval that is the setting follows it [blocks-1b].
#[test]
fn a_chance_naming_a_setting_is_fixed_at_load() {
    let backend = engine();
    let src = "block Bloom {
    let grow_time = 8min
    let odds = 0.25

    on every grow_time, chance: odds {
        block.stage = 1
    }
}
";
    let linked = bloom_mod_on(&backend, src);
    let decls = declared(&backend, &linked);
    let timers = items(at(&decls, "script.block_timers"));
    assert_eq!(timers.len(), 1);
    let form = format!("{:?}", at(&timers[0], "form"));
    assert!(form.contains("ChanceIn"), "the interval follows: {form}");
    assert!(form.contains("grow_time"), "the interval follows: {form}");
    assert!(!form.contains("odds"), "the chance is no setting's: {form}");
    assert!(form.contains("0.25"), "the chance is its number: {form}");
}

// ---- Run: the glue against a scripted engine ----------------------------------------

/// `world.clock.is_night` is false in a world with no day (`sun-of` gives none): the
/// bloom that grows only at night stands still [decided under the owner's
/// delegation, 2026-11-15].
#[test]
fn a_world_with_no_day_is_never_night() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        if !world.clock.is_night { return }
        block.stage = 3
    }
}
",
    );
    // At night it grows.
    let run = run_on(&linked, bloom_host(), bloom_timer());
    assert_eq!(set(&run).len(), 1, "{:?}", run.host.log);
    // No day: `option<sun>` none.
    let mut h = bloom_host();
    h.on("manifold:world/world-time#sun-of", |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let run = run_on(&linked, h, bloom_timer());
    assert_eq!(asked(&run, "sun-of").len(), 1, "asked");
    assert!(set(&run).is_empty(), "not night: {:?}", run.host.log);
}

/// `random(in: a..b)` is keyed by the run's subject, the call's place and the run's
/// draws so far (the mod is the engine's key, by the calling module): two calls at
/// two places, and one place drawn twice, each ask with a key of their own, and the
/// whole number has both ends in [T4; decided under the owner's delegation,
/// 2026-11-15].
#[test]
fn draws_are_keyed_by_the_subject_the_place_and_the_draws_so_far() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        var n = random(in: 1..3)
        n += random(in: 1..3)
        for k in [1, 2] {
            n += random(in: 0..1)
        }
        block.stage = max(min(n, 4), 0)
    }
}
",
    );
    let mut h = bloom_host();
    h.on("manifold:world/world-time#random", |_, _| {
        Ok(vec![Val::I64(5)])
    });
    let run = run_on(&linked, h, bloom_timer());
    let draws = asked(&run, "random");
    assert_eq!(draws.len(), 4, "{:?}", run.host.log);
    // The subject: the run's cell's, the same for every draw, and not zero.
    let subject = draws[0][2];
    assert_ne!(subject, Val::I64(0));
    assert!(draws.iter().all(|d| d[2] == subject), "{draws:?}");
    // Each key differs: two places, and one place drawn twice.
    let keys: Vec<Val> = draws.iter().map(|d| d[3]).collect();
    for i in 0..keys.len() {
        for j in i + 1..keys.len() {
            assert_ne!(keys[i], keys[j], "draws {i} and {j}: {keys:?}");
        }
    }
    // 5 in 1..3 is 1 + 5 mod 3 = 3, twice; 5 in 0..1 is 1, twice: 8, held to 4.
    assert_eq!(set(&run).len(), 1);
    assert_eq!(set(&run)[0].1, Val::I32(1004), "{:?}", set(&run));
}

/// `random_offset(within: n)` is uniform over the cube, (0, 0, 0) included: each
/// axis is drawn from -n to n, so a draw at the middle is the block's own place [B6;
/// decided under the owner's delegation, 2026-11-15].
#[test]
fn random_offset_includes_the_blocks_own_place() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        world.set_block(block.position + random_offset(within: 2), to: @m:water) ?? return
    }
}
",
    );
    let place = |drawn: i64| {
        let mut h = bloom_host();
        h.on("manifold:world/world-time#random", move |_, _| {
            Ok(vec![Val::I64(drawn)])
        });
        let run = run_on(&linked, h, bloom_timer());
        let draws = asked(&run, "random");
        assert_eq!(draws.len(), 3, "one draw an axis");
        let s = set(&run);
        assert_eq!(s.len(), 1, "{:?}", run.host.log);
        s[0].0
    };
    // 2 of the 5 values -2..2 is 0: the block's own place.
    assert_eq!(place(2), [Val::I32(5), Val::I32(64), Val::I32(-3)]);
    // The ends are in: 0 is -2, 4 is 2.
    assert_eq!(place(0), [Val::I32(3), Val::I32(62), Val::I32(-5)]);
    assert_eq!(place(4), [Val::I32(7), Val::I32(66), Val::I32(-1)]);
}

/// The jar the next two tests break: a component kept on the block's cell, whose
/// `on broken` changes the record it reads.
const JAR: &str = "component Jar {
    var count = 0

    pub fn bump(n: int) {
        count += n
    }
}

block Bloom {
    let grow_time = 8min
    needs jar: Jar

    on use(player: Player) {
        jar.bump(1)
    }

    on broken(by: Player?) {
        jar.bump(5)
    }
}
";

/// The host for a broken jar: its cell's record holds `count` 1, the record the
/// broken block kept `count` 2 (zigzag 2 and 4).
fn jar_host() -> Scripted {
    let mut h = bloom_host();
    h.on("manifold:world/world-edit#component-at", |cx, args| {
        let rp = args[7].i32() as u32;
        let at = cx.alloc(&[2u8]);
        cx.u8(rp, 0);
        cx.u8(rp + 4, 1);
        cx.u32(rp + 8, at);
        cx.u32(rp + 12, 1);
        Ok(vec![])
    });
    h.on(
        "manifold:world/world-edit#broken-component-at",
        |cx, args| {
            let rp = args[7].i32() as u32;
            let at = cx.alloc(&[4u8]);
            cx.u8(rp, 0);
            cx.u8(rp + 4, 1);
            cx.u32(rp + 8, at);
            cx.u32(rp + 12, 1);
            Ok(vec![])
        },
    );
    h.on("manifold:world/world-edit#set-component", |cx, args| {
        cx.u8(args[13].i32() as u32, 0);
        Ok(vec![])
    });
    h
}

/// What `on broken` changes in the record is not kept: it reads the record the block
/// held when it broke and changes it, and nothing is written back [decided under the
/// owner's delegation, 2026-12-04].
#[test]
fn what_on_broken_changes_in_the_record_is_not_written_back() {
    let linked = bloom_mod(JAR);
    let run = run_on(&linked, jar_host(), bloom_broken());
    assert_eq!(
        asked(&run, "broken-component-at").len(),
        1,
        "{:?}",
        run.host.log
    );
    // It read the kept record and changed it, 2 + 5.
    assert!(
        asked(&run, "set-component").is_empty(),
        "nothing written back: {:?}",
        run.host.log
    );
    // While a standing block's use writes its record back.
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
    let mut h = jar_host();
    h.on("manifold:entity/entity#player-by-peer", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 0);
        Ok(vec![])
    });
    let run = run_on(&linked, h, used);
    let written = asked(&run, "set-component");
    assert_eq!(written.len(), 1, "{:?}", run.host.log);
}

/// Against an engine without `broken_records`, `on broken` reads the cell's record
/// (`component-at`), as before, and the build goes on [decided under the owner's
/// delegation, 2026-12-04].
#[test]
fn on_broken_reads_the_cells_record_against_an_engine_without_broken_records() {
    let older = without(&["broken_records"]).expect("an engine");
    let linked = bloom_mod_on(&older, JAR);
    let imports: Vec<&str> = linked.pir.imports.iter().map(|i| i.name.as_str()).collect();
    assert!(!imports.contains(&"broken-component-at"), "{imports:?}");
    let run = run_on(&linked, jar_host(), bloom_broken());
    let read = asked(&run, "component-at");
    assert_eq!(read.len(), 1, "{:?}", run.host.log);
    assert_eq!(
        String::from_utf8(bytes(&run, read[0][5], read[0][6])).unwrap(),
        "m:jar"
    );
    // With it, the kept record.
    let linked = bloom_mod(JAR);
    assert!(
        linked
            .pir
            .imports
            .iter()
            .any(|i| i.name == "broken-component-at")
    );
}

/// `drop_all()` on an entity's inventory fails the run in words: only a block's own
/// container is dropped [the owner's decision, 2026-12-04].
#[test]
fn drop_all_on_an_entitys_inventory_fails_the_run() {
    let backend = engine();
    let mut db = Db::new(Arc::clone(&backend));
    let mut assets = Assets::parse("block m:water\nitem m:petal\n");
    let def = BLOOM_DEF.replace(
        "\"manifold:usable\": true",
        "\"manifold:usable\": true, \"manifold:container_layout\": \"base:chest\"",
    );
    assets.add_block(patina_manifold::block_defs::read("bloom.ron", &def).unwrap());
    db.set_assets(assets);
    db.set_file(
        "scripts/bloom.pta",
        "block Bloom {
    needs storage: Inventory

    on broken(by: Player?) {
        storage.drop_all()
    }
}
"
        .to_string(),
    );
    let linked = linked(db.build("m", &Default::default()));
    let mut run = Machine::new(&linked.pir, Scripted::new());
    // An entity's inventory (handle 2, id 20), outside any block's run.
    let out: Result<Vec<Val>, Trap> = run.call(
        patina_manifold::block_inventory::INVENTORY_DROP_ALL,
        &[Val::I64(2), Val::I64(20)],
    );
    assert!(out.is_err(), "the run fails");
    let said = run.host.failing.join(" / ");
    assert!(
        said.contains("an entity's inventory isn't dropped"),
        "{said}"
    );
    assert!(asked(&run, "drop-all-from-block").is_empty());
}

/// `world.block_at(p)` is none where the chunk isn't loaded (and in a world that
/// isn't open), and the run goes on; any other refusal fails it [B6].
#[test]
fn block_at_is_none_where_the_chunk_isnt_loaded() {
    let linked = bloom_mod(
        "block Bloom {
    let grow_time = 8min

    on every ~grow_time {
        let above = world.block_at(block.position.above, as: @m:bloom) ?? return
        if above.stage >= 0 {
            block.stage = 4
        }
    }
}
",
    );
    // The cell above answers `case` (an `edit-error`'s), or a bloom at stage 3.
    let host = |case: Option<u8>| {
        let mut h = bloom_host();
        h.on("manifold:world/world-edit#block-at", move |cx, args| {
            let rp = args[5].i32() as u32;
            let above = args[3].i32() == 65;
            match case {
                Some(c) if above => {
                    cx.u8(rp, 1);
                    cx.u8(rp + 4, c);
                }
                _ => {
                    cx.u8(rp, 0);
                    cx.u32(rp + 4, if above { 1003 } else { 1000 });
                }
            }
            Ok(vec![])
        });
        h
    };
    let run = run_on(&linked, host(None), bloom_timer());
    assert_eq!(set(&run).len(), 1, "a bloom above, loaded: read");
    // `unloaded` (case 0) and `unknown-space` (case 5): none, and the run goes on.
    for case in [0u8, 5] {
        let run = run_on(&linked, host(Some(case)), bloom_timer());
        assert!(set(&run).is_empty(), "case {case}: read as none");
    }
}

/// `take(slot)` of a slot past the last is none, as the engine's `not-enough(0)`
/// says, and the run goes on [the owner's decision, 2026-12-04].
#[test]
fn a_slot_past_the_last_is_taken_as_none() {
    let backend = engine();
    let mut db = Db::new(Arc::clone(&backend));
    let mut assets = Assets::parse("block m:water\nitem m:petal\n");
    let def = BLOOM_DEF.replace(
        "\"manifold:usable\": true",
        "\"manifold:usable\": true, \"manifold:container_layout\": \"base:chest\"",
    );
    assets.add_block(patina_manifold::block_defs::read("bloom.ron", &def).unwrap());
    db.set_assets(assets);
    db.set_file(
        "scripts/bloom.pta",
        "block Bloom {
    needs storage: Inventory

    on use(player: Player) {
        let s = storage.take(99) ?? return
        player.receive(s)
    }
}
"
        .to_string(),
    );
    let linked = linked(db.build("m", &Default::default()));
    let mut h = Scripted::new();
    // `result<held, amount-error>`: `not-enough(0)`, the slot holding nothing.
    h.on("manifold:item/amounts#lift-from-block", |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 8, 0);
        cx.u64(rp + 16, 0);
        Ok(vec![])
    });
    let mut run = Machine::new(&linked.pir, h);
    let out = run.call(
        patina_manifold::block_inventory::BLOCK_TAKE,
        &[Val::I64(0), Val::I64(0), Val::I64(99)],
    );
    assert!(out.is_ok(), "{out:?} {:?}", run.host.failing);
    assert!(run.host.failing.is_empty(), "{:?}", run.host.failing);
    assert_eq!(out.unwrap()[0], Val::I32(0), "none");
    assert_eq!(asked(&run, "lift-from-block").len(), 1);
}

/// Against an engine without `block_containers`, a mod whose block names its
/// container isn't built, and says why, as one naming a brain's style isn't
/// against an engine without `brain_style` [B3; the owner's decision, 2026-12-05].
/// `drop_all()` is a block's container's too. A block that names none builds.
#[test]
fn a_block_container_against_an_engine_without_block_containers_is_not_built() {
    let older = without(&["block_containers"]).expect("an engine");
    let def = BLOOM_DEF.replace(
        "\"manifold:usable\": true",
        "\"manifold:usable\": true, \"manifold:container_layout\": \"base:chest\"",
    );
    let build = |src: &str| {
        let mut db = Db::new(Arc::clone(&older));
        let mut assets = Assets::parse(
            "block m:water
item m:petal
",
        );
        assets.add_block(patina_manifold::block_defs::read("bloom.ron", &def).unwrap());
        db.set_assets(assets);
        db.set_file("scripts/bloom.pta", src.to_string());
        db.build("m", &Default::default())
    };
    for src in [
        "block Bloom {
    needs storage: Inventory

    on use(player: Player) {
        let s = storage.take(0) ?? return
        player.receive(s)
    }
}
",
        "block Bloom {
    needs storage: Inventory

    on broken {
        storage.drop_all()
    }
}
",
    ] {
        let b = build(src);
        assert!(
            b.linked.is_none(),
            "it isn't built:
{src}"
        );
        let words: Vec<&str> = b.diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert!(
            words.iter().any(|w| w.contains("block_containers")),
            "{words:#?}"
        );
    }
    // A block that names no container builds against it.
    let _ = linked(build(
        "block Bloom {
    on use(player: Player) {
        block.stage = 1
    }
}
",
    ));
}
