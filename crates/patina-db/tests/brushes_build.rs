//! A `cell` brush compiled (rung 16, stage 4): an extender of the editor's
//! `enki:brush`, run here in the interpreter as the editor's kernel instance would
//! call it. The messages are Enki's brush API 1.1 (postcard), laid out field by field
//! as `enki-brush-api`'s golden tests pin them (`wire.rs`: the 1.0 messages, and
//! `named_blocks_bytes_are_pinned` and `named_values_and_value_types_bytes_are_pinned`
//! for the tags): a request is written here, and the reply read. Fails without an
//! engine.

mod brush_wire;
mod review_backend_support;

use brush_wire::*;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn strata() -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    let src = review_backend_support::read("examples/scripts/10-scatter-brush/strata.pta");
    Some(linked(build(&backend, &[("strata.pta", &src)])))
}

fn one(name: &str, src: &str) -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    Some(linked(build(&backend, &[(name, src)])))
}

/// One column at x = 0, z = 0: air at y = 0, solid (value 9) up to y = 5; bands of
/// values 5, 6 and 7, two thick. Air is value 0, of type 0.
fn column() -> Req {
    let mut r = Req::row(
        &[0, 9, 9, 9, 9, 9],
        &[0],
        &[(0, 0), (5, 1), (6, 2), (7, 3), (9, 4)],
    );
    r.size = [1, 6, 1];
    r.targets = (0..6).map(|y| ([0, y, 0], y as u64)).collect();
    r.seed = 7;
    r.option("thickness", Opt::Int(2))
        .option("bands", Opt::Blocks(vec![5, 6, 7]))
}

#[test]
fn strata_describes_its_options_and_the_blocks_it_names() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    let got = describe(&mut run, b"enki:brush");
    let row = W::default()
        .uint(1) // one row
        .str("game:strata")
        .uint(1) // one block named: its code's air
        .str("manifold:air")
        .0;
    let want = W::default()
        .uint(1)
        .uint(1) // version 1.1
        .uint(1) // one brush
        .str("game:strata")
        .plain("Strata")
        .uint(2) // two options, in their settings' order
        .str("bands")
        .plain("bands")
        .uint(5) // OptionKind::Blocks
        .uint(3)
        .str("base:stone")
        .str("base:sandstone")
        .str("base:red_sandstone")
        .str("thickness")
        .plain("thickness")
        .uint(0) // OptionKind::Int { 3, 1, 8 }
        .int(3)
        .int(1)
        .int(8)
        .uint(0) // Targeting::PerTarget
        .byte(0) // read_reach
        .byte(0) // write_reach
        .byte(0) // needs_seed: its code draws nothing
        .uint(1) // one extension
        .ext(1, &row) // NAMED_BLOCKS
        .0;
    assert_eq!(got, want);
    // Another point: nothing.
    assert!(describe(&mut run, b"other:point").is_empty());
}

#[test]
fn strata_paints_bands_and_leaves_air() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    // bands[(y div 2) % 3]: y = 1 is the first band, 2 and 3 the second, 4 and 5 the
    // third. Air (y = 0) is left: no write.
    assert_eq!(
        writes(&mut run, "game:strata", &column()),
        vec![
            ([0, 1, 0], 5, 1),
            ([0, 2, 0], 6, 2),
            ([0, 3, 0], 6, 3),
            ([0, 4, 0], 7, 4),
            ([0, 5, 0], 7, 5),
        ]
    );
    // It called nothing of the host: the editor's sandbox has nothing to answer.
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
    // A batch resumed reads the same, past its resume bytes.
    let mut resumed = column();
    resumed.resume = Some(vec![9, 9]);
    assert_eq!(writes(&mut run, "game:strata", &resumed).len(), 5);
}

#[test]
fn two_states_of_one_block_are_the_same_block() {
    let Some(linked) = one(
        "glaze.pta",
        "brush Glaze {
    fn cell(at: BlockPos, now: Block) -> Block? {
        if now == @base:grass { return @base:glass }
        return none
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    // Its code names grass, then glass.
    let d = describe(&mut run, b"enki:brush");
    let row = W::default()
        .uint(1)
        .str("game:glaze")
        .uint(2)
        .str("base:grass")
        .str("base:glass")
        .0;
    let tail = W::default().uint(1).ext(1, &row).0;
    assert!(d.ends_with(&tail), "{d:?}");
    // Values 3 and 4 are two states of grass (type 1); grass's default state is 3,
    // glass is 20, and 8 is stone.
    let req = Req::row(&[3, 4, 8], &[3, 20], &[(3, 1), (4, 1), (8, 2), (20, 5)]);
    assert_eq!(
        writes(&mut run, "game:glaze", &req),
        vec![([0, 0, 0], 20, 0), ([1, 0, 0], 20, 1)]
    );
}

#[test]
fn a_value_the_editor_gave_no_type_is_the_same_only_as_itself() {
    let Some(linked) = one(
        "swap.pta",
        "brush Swap {
    let from: Block = @base:stone
    fn cell(at: BlockPos, now: Block) -> Block? {
        if now == from { return @base:glass }
        return none
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    // 77 has no type; 78 has none either, and is another block; 3 is typed.
    let req = Req::row(&[77, 78, 3], &[20], &[(3, 1), (20, 5)]).option("from", Opt::Block(77));
    assert_eq!(
        writes(&mut run, "game:swap", &req),
        vec![([0, 0, 0], 20, 0)]
    );
    // A block option's type is the call's: any state of it matches.
    let req = Req::row(&[3, 4, 8], &[20], &[(3, 1), (4, 1), (8, 2), (20, 5)])
        .option("from", Opt::Block(4));
    assert_eq!(
        writes(&mut run, "game:swap", &req),
        vec![([0, 0, 0], 20, 0), ([1, 0, 0], 20, 1)]
    );
}

#[test]
fn the_failures_invoke_says() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    let req = column().bytes();
    assert_eq!(
        invoke(&mut run, "other:point", "game:strata", &req),
        Answer::Failed(0, String::new())
    );
    assert_eq!(
        invoke(&mut run, "enki:brush", "game:nope", &req),
        Answer::Failed(1, String::new())
    );
    let bad = |run: &mut Run<'_>, req: Req| match invoke(
        run,
        "enki:brush",
        "game:strata",
        &req.bytes(),
    ) {
        Answer::Failed(2, words) => words,
        other => panic!("bad input wanted: {other:?}"),
    };
    let mut other = column();
    other.major = 2;
    assert!(bad(&mut run, other).contains("brush API 1.x"));
    // Brush API 1.1's tags are needed, and must be well formed.
    let mut none = column();
    none.exts.clear();
    assert!(bad(&mut run, none).contains("lacks a tag"));
    let mut unsorted = column();
    unsorted.exts[1].1 = value_types(&[(5, 1), (0, 0)]);
    assert!(bad(&mut run, unsorted).contains("malformed"));
    let mut twice = column();
    twice.exts[1].1 = value_types(&[(0, 0), (0, 0)]);
    assert!(bad(&mut run, twice).contains("malformed"));
    let mut fewer = column();
    fewer.exts[0].1 = named_values(&[]);
    assert!(bad(&mut run, fewer).contains("malformed"));
    let mut longer = column();
    longer.exts[0].1.push(0);
    assert!(bad(&mut run, longer).contains("malformed"));
    // A tag this brush doesn't know is passed over.
    let mut newer = column();
    newer.exts.insert(0, (77, vec![1, 2, 3]));
    assert_eq!(writes(&mut run, "game:strata", &newer).len(), 5);
}

#[test]
fn a_target_not_loaded_or_outside_the_region_is_an_error() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    // y = 2's chunk wasn't loaded: bit 2.
    let mut req = column();
    req.missing = vec![1 << 2];
    req.targets = vec![([0, 1, 0], 1), ([0, 2, 0], 2)];
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:strata", &req.bytes()) else {
        panic!()
    };
    assert_eq!(
        read_reply(&reply),
        Read::Error(
            "read-unloaded".into(),
            "enki.brush.error.read_unloaded".into(),
            vec!["x=0".into(), "y=2".into(), "z=0".into()]
        )
    );
    let mut req = column();
    req.targets = vec![([3, 1, 0], 1)];
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:strata", &req.bytes()) else {
        panic!()
    };
    let Read::Error(code, ..) = read_reply(&reply) else {
        panic!()
    };
    assert_eq!(code, "read-out-of-reach");
}

#[test]
fn a_fault_refuses_the_batch_with_its_file_and_line() {
    let Some(linked) = one(
        "broken.pta",
        "brush Broken {
    let thickness: 1..8 = 3
    fn cell(at: BlockPos, now: Block) -> Block? {
        if at.y % (thickness - thickness) == 0 { return none }
        return none
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let req = Req::row(&[9], &[], &[(9, 4)]).option("thickness", Opt::Int(3));
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:broken", &req.bytes()) else {
        panic!()
    };
    let Read::Error(code, key, args) = read_reply(&reply) else {
        panic!()
    };
    assert_eq!(
        (code.as_str(), key.as_str()),
        ("patina.fault", "engine.plain")
    );
    assert!(
        args[0].starts_with("text=scripts/broken.pta:4: "),
        "{args:?}"
    );
}

#[test]
fn a_draw_is_the_strokes_seed_and_the_place() {
    let Some(linked) = one(
        "speckle.pta",
        "brush Speckle {
    let bands: [Block] = [@base:stone, @base:sandstone]
    fn cell(at: BlockPos, now: Block) -> Block? {
        return bands[random(in: 0..1)]
    }
}
",
    ) else {
        return;
    };
    let wide = |seed: u64| {
        let mut r = Req::row(&[9; 64], &[], &[(5, 1), (6, 2), (9, 4)])
            .option("bands", Opt::Blocks(vec![5, 6]));
        r.seed = seed;
        r
    };
    let mut answers = Vec::new();
    for seed in [7, 7, 8] {
        let mut run = Run::new(&linked, Scripted::new());
        let w = writes(&mut run, "game:speckle", &wide(seed));
        answers.push(w.iter().map(|(_, v, _)| *v).collect::<Vec<_>>());
    }
    assert_eq!(answers[0], answers[1], "the same stroke draws the same");
    assert_ne!(answers[0], answers[2], "another stroke draws otherwise");
    assert!(
        answers[0].contains(&5) && answers[0].contains(&6),
        "{:?}",
        answers[0]
    );
    // Its descriptor asks for the seed, and it names no block in its code.
    let mut run = Run::new(&linked, Scripted::new());
    let d = describe(&mut run, b"enki:brush");
    let row = W::default().uint(1).str("game:speckle").uint(0).0;
    let tail = W::default()
        .uint(0) // PerTarget
        .byte(0)
        .byte(0)
        .byte(1) // needs_seed
        .uint(1)
        .ext(1, &row)
        .0;
    assert!(d.ends_with(&tail), "{d:?}");
}

/// A brush's own mask [E3; brush-mask]: the batch writes only where it holds, given
/// what `cell` is given; `cell` isn't called elsewhere.
#[test]
fn a_brushs_own_mask_narrows_where_it_paints() {
    let Some(linked) = one(
        "glaze.pta",
        "brush Glaze {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return @base:glass
    }

    fn mask(at: BlockPos, now: Block) -> bool {
        return now == @base:sandstone
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    // Its code names glass (in `cell`), then sandstone (in `mask`).
    let d = describe(&mut run, b"enki:brush");
    let row = W::default()
        .uint(1)
        .str("game:glaze")
        .uint(2)
        .str("base:glass")
        .str("base:sandstone")
        .0;
    let tail = W::default().uint(1).ext(1, &row).0;
    assert!(d.ends_with(&tail), "{d:?}");
    // 10 and 11 are two states of sandstone (type 3), 8 is stone, 0 air; glass is 20.
    let req = Req::row(
        &[10, 8, 11, 0],
        &[20, 10],
        &[(0, 0), (8, 2), (10, 3), (11, 3), (20, 5)],
    );
    assert_eq!(
        writes(&mut run, "game:glaze", &req),
        vec![([0, 0, 0], 20, 0), ([2, 0, 0], 20, 2)]
    );
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
}

/// A fault in a mask refuses the batch with the mask's file and line, as one in
/// `cell` does [E7; brush-mask].
#[test]
fn a_masks_fault_refuses_the_batch_with_its_line() {
    let Some(linked) = one(
        "cracked.pta",
        "brush Cracked {
    let thickness: 1..8 = 3
    fn cell(at: BlockPos, now: Block) -> Block? {
        return none
    }
    fn mask(at: BlockPos, now: Block) -> bool {
        return at.y % (thickness - thickness) == 0
    }
}
",
    ) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let req = Req::row(&[9], &[], &[(9, 4)]).option("thickness", Opt::Int(3));
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:cracked", &req.bytes()) else {
        panic!()
    };
    let Read::Error(code, key, args) = read_reply(&reply) else {
        panic!()
    };
    assert_eq!(
        (code.as_str(), key.as_str()),
        ("patina.fault", "engine.plain")
    );
    assert!(
        args[0].starts_with("text=scripts/cracked.pta:7: "),
        "{args:?}"
    );
}

/// A mask's draws are a stream of their own at each position: a brush with a mask
/// draws in `cell` what it draws without one, where both run [brush-mask, M3].
#[test]
fn a_masks_draws_leave_cells_draws_as_they_are() {
    const CELL: &str = "    let bands: [Block] = [@base:stone, @base:sandstone]
    fn cell(at: BlockPos, now: Block) -> Block? {
        return bands[random(in: 0..1)]
    }
";
    let plain = format!("brush Speckle {{\n{CELL}}}\n");
    // Always true, but it draws first.
    let drawn = format!(
        "brush Speckle {{\n{CELL}    fn mask(at: BlockPos, now: Block) -> bool {{\n        return random(in: 0..1) >= 0\n    }}\n}}\n"
    );
    // True on about half the positions, by its own draw.
    let half = format!(
        "brush Speckle {{\n{CELL}    fn mask(at: BlockPos, now: Block) -> bool {{\n        return random(in: 0..1) == 0\n    }}\n}}\n"
    );
    let wide = || {
        let mut r = Req::row(&[9; 64], &[], &[(5, 1), (6, 2), (9, 4)])
            .option("bands", Opt::Blocks(vec![5, 6]));
        r.seed = 7;
        r
    };
    let run_it = |src: &str| {
        let linked = one("speckle.pta", src)?;
        let mut run = Run::new(&linked, Scripted::new());
        Some(writes(&mut run, "game:speckle", &wide()))
    };
    let Some(plain) = run_it(&plain) else { return };
    let Some(drawn) = run_it(&drawn) else { return };
    let Some(half) = run_it(&half) else { return };
    assert_eq!(drawn, plain, "a mask that draws leaves cell's draws");
    assert!(
        !half.is_empty() && half.len() < plain.len(),
        "the mask's own draw narrows: {} of {}",
        half.len(),
        plain.len()
    );
    for w in &half {
        assert!(
            plain.contains(w),
            "{w:?} is what the brush paints there unmasked"
        );
    }
}

/// The settings of [E6]'s decided example as options: a step on a whole number, on a
/// decimal and on an angle, which goes to the panel in degrees with its unit
/// (`OPTION_INFO`, tag 8, as `option_info_bytes_are_pinned` lays it out). A value
/// the panel let through as typed is read inside the range and on the step.
const NOTCHES: &str = "brush Notches {
    let size: 0..100 step 5 = 20           // 0, 5, 10 … 100
    let strength: 0.0..1.0 step 0.25 = 0.5
    let turn: 0deg..360deg step 15deg = 0deg

    fn cell(at: BlockPos, now: Block) -> Block? {
        if at.x == 0 && size == 20 { return @base:stone }
        if at.x == 1 && strength == 0.5 { return @base:stone }
        if at.x == 2 && turn == 30deg { return @base:stone }
        if at.x == 3 && size == 100 && strength == 0.0 && turn == 360deg { return @base:stone }
        return none
    }
}
";

#[test]
fn a_ranges_step_and_unit_are_its_options_info_and_hold_what_it_reads() {
    let Some(linked) = one("notches.pta", NOTCHES) else {
        return;
    };
    let mut run = Run::new(&linked, Scripted::new());
    let d = describe(&mut run, b"enki:brush");
    let opts = W::default()
        .uint(3)
        .str("size")
        .plain("size")
        .uint(0) // Int { 20, 0, 100 }
        .int(20)
        .int(0)
        .int(100)
        .str("strength")
        .plain("strength")
        .uint(1) // Float { 0.5, 0.0, 1.0 }
        .raw(&0.5f64.to_le_bytes())
        .raw(&0.0f64.to_le_bytes())
        .raw(&1.0f64.to_le_bytes())
        .str("turn")
        .plain("turn")
        .uint(1) // Float { 0, 0, 360 }: degrees
        .raw(&0.0f64.to_le_bytes())
        .raw(&0.0f64.to_le_bytes())
        .raw(&360.0f64.to_le_bytes())
        .0;
    assert!(
        d.windows(opts.len()).any(|w| w == opts),
        "the options, the angle in degrees: {d:?}"
    );
    let info = W::default()
        .uint(1)
        .str("game:notches")
        .uint(3)
        .str("size")
        .byte(1)
        .raw(&5.0f64.to_le_bytes())
        .byte(0) // no unit
        .byte(1)
        .plain("0, 5, 10 … 100")
        .str("strength")
        .byte(1)
        .raw(&0.25f64.to_le_bytes())
        .byte(0)
        .byte(0) // no tooltip
        .str("turn")
        .byte(1)
        .raw(&15.0f64.to_le_bytes())
        .byte(1)
        .plain("°")
        .byte(0)
        .0;
    let ext = W::default().ext(8, &info).0;
    assert!(d.ends_with(&ext), "{d:?}");
    // Stone is value 1, of type 1; air 0.
    let req = |size: i64, strength: f64, turn: f64| {
        // Its code names stone, value 1.
        Req::row(&[0, 0, 0, 0], &[1], &[(0, 0), (1, 1)])
            .option("size", Opt::Int(size))
            .option("strength", Opt::Float(strength))
            .option("turn", Opt::Float(turn))
    };
    let xs = |run: &mut Run<'_>, r: &Req| -> Vec<i64> {
        writes(run, "game:notches", r)
            .into_iter()
            .map(|(at, _, _)| at[0])
            .collect()
    };
    // The values on their steps, as the panel's slider gives them: 30 degrees is
    // the code's `30deg`.
    assert_eq!(xs(&mut run, &req(20, 0.5, 30.0)), [0, 1, 2]);
    // Typed off the steps: each to the nearest step.
    assert_eq!(xs(&mut run, &req(22, 0.6, 37.0)), [0, 1, 2]);
    assert_eq!(xs(&mut run, &req(23, 0.35, 22.0)), Vec::<i64>::new());
    // Past the ends: the ends. A NaN is the low end.
    assert_eq!(xs(&mut run, &req(1000, f64::NAN, 9999.0)), [3]);
    assert_eq!(xs(&mut run, &req(-5, -1.0, 400.0)), Vec::<i64>::new());
}
