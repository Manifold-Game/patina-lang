//! A `cell` brush compiled (rung 16, stage 4): an extender of the editor's
//! `enki:brush`, run here in the interpreter as the editor's kernel instance would
//! call it. The messages are Enki's brush API 1.1 (postcard), laid out field by field
//! as `enki-brush-api`'s golden tests pin them (`wire.rs`: the 1.0 messages, and
//! `named_blocks_bytes_are_pinned` and `named_values_and_value_types_bytes_are_pinned`
//! for the tags): a request is written here, and the reply read. Fails without an
//! engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// Where the test puts the call's words and bytes.
const AT: u32 = 3 << 20;

/// A postcard writer.
#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn uint(mut self, mut v: u64) -> Self {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.0.push(b);
                return self;
            }
            self.0.push(b | 0x80);
        }
    }
    fn int(self, v: i64) -> Self {
        self.uint(((v << 1) ^ (v >> 63)) as u64)
    }
    fn byte(mut self, b: u8) -> Self {
        self.0.push(b);
        self
    }
    fn raw(mut self, b: &[u8]) -> Self {
        self.0.extend_from_slice(b);
        self
    }
    fn str(self, s: &str) -> Self {
        self.uint(s.len() as u64).raw(s.as_bytes())
    }
    /// `engine.plain` with its `text` argument.
    fn plain(self, text: &str) -> Self {
        self.str("engine.plain")
            .uint(1)
            .str("text")
            .uint(0)
            .str(text)
    }
    /// An extension: its tag, then its payload as bytes.
    fn ext(self, tag: u64, payload: &[u8]) -> Self {
        self.uint(tag).uint(payload.len() as u64).raw(payload)
    }
}

/// `NAMED_VALUES` (tag 2): the named blocks' values.
fn named_values(values: &[u32]) -> Vec<u8> {
    let mut w = W::default().uint(values.len() as u64);
    for v in values {
        w = w.uint(u64::from(*v));
    }
    w.0
}

/// `VALUE_TYPES` (tag 3): (value, type) pairs, as given.
fn value_types(pairs: &[(u32, u32)]) -> Vec<u8> {
    let mut w = W::default().uint(pairs.len() as u64);
    for (v, t) in pairs {
        w = w.uint(u64::from(*v)).uint(u64::from(*t));
    }
    w.0
}

/// An option as a stroke resolved it (`ResolvedValue`).
enum Opt {
    Int(i64),
    Block(u32),
    Blocks(Vec<u32>),
}

/// An `ApplyRequest`: the region at `min` of `size` with `values`, its cells not
/// loaded (`missing`, a bit each), the targets with their evaluation indices, the
/// options, the seed, and its extensions (by default the named blocks' values and the
/// call's types).
struct Req {
    major: u64,
    min: [i32; 3],
    size: [u32; 3],
    values: Vec<u32>,
    missing: Vec<u64>,
    targets: Vec<([i32; 3], u64)>,
    options: Vec<(&'static str, Opt)>,
    seed: u64,
    resume: Option<Vec<u8>>,
    exts: Vec<(u64, Vec<u8>)>,
}

impl Req {
    /// A row of cells along x from 0, a target each (its index its x), with the
    /// named blocks' `named` values and the call's `types`.
    fn row(values: &[u32], named: &[u32], types: &[(u32, u32)]) -> Req {
        Req {
            major: 1,
            min: [0, 0, 0],
            size: [values.len() as u32, 1, 1],
            values: values.to_vec(),
            missing: Vec::new(),
            targets: (0..values.len() as i32)
                .map(|x| ([x, 0, 0], x as u64))
                .collect(),
            options: Vec::new(),
            seed: 0,
            resume: None,
            exts: vec![(2, named_values(named)), (3, value_types(types))],
        }
    }

    fn option(mut self, id: &'static str, value: Opt) -> Req {
        self.options.push((id, value));
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let mut w = W::default().uint(self.major).uint(1);
        for v in self.min {
            w = w.int(i64::from(v));
        }
        for v in self.size {
            w = w.uint(u64::from(v));
        }
        let bytes: Vec<u8> = self.values.iter().flat_map(|v| v.to_le_bytes()).collect();
        w = w
            .uint(bytes.len() as u64)
            .raw(&bytes)
            .uint(self.missing.len() as u64);
        for m in &self.missing {
            w = w.uint(*m);
        }
        w = w.uint(self.targets.len() as u64);
        for (pos, index) in &self.targets {
            for v in pos {
                w = w.int(i64::from(*v));
            }
            w = w.uint(*index);
        }
        w = w.uint(self.options.len() as u64);
        for (id, value) in &self.options {
            w = w.str(id);
            w = match value {
                Opt::Int(n) => w.uint(0).int(*n),
                Opt::Block(v) => w.uint(3).uint(u64::from(*v)),
                Opt::Blocks(vs) => {
                    let mut w = w.uint(5).uint(vs.len() as u64);
                    for v in vs {
                        w = w.uint(u64::from(*v));
                    }
                    w
                }
            };
        }
        // seed, write_reach, resume, max_writes, value_count, extensions
        w = w.uint(self.seed).byte(0);
        w = match &self.resume {
            None => w.byte(0),
            Some(r) => w.byte(1).uint(r.len() as u64).raw(r),
        };
        w = w.uint(1 << 18).uint(400).uint(self.exts.len() as u64);
        for (tag, payload) in &self.exts {
            w = w.ext(*tag, payload);
        }
        w.0
    }
}

/// What `invoke` gave: the reply's bytes, or the failure's case and words.
#[derive(Debug, PartialEq)]
enum Answer {
    Reply(Vec<u8>),
    Failed(u8, String),
}

fn put(run: &mut Run<'_>, at: u32, bytes: &[u8]) -> (Val, Val) {
    run.m.mem.ensure(at + bytes.len() as u32 + 8);
    run.m.mem.write(at, bytes).unwrap();
    (Val::I32(at as i32), Val::I32(bytes.len() as i32))
}

fn word(run: &Run<'_>, at: u32) -> u32 {
    let b = &run.m.mem.bytes[at as usize..at as usize + 4];
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn invoke(run: &mut Run<'_>, point: &str, entry: &str, input: &[u8]) -> Answer {
    let (pp, pl) = put(run, AT, point.as_bytes());
    let (ep, el) = put(run, AT + 4096, entry.as_bytes());
    let (ip, il) = put(run, AT + 8192, input);
    let out = run
        .call("patina.export.ext_invoke", &[pp, pl, ep, el, ip, il])
        .expect("invoke runs");
    let Val::I32(rp) = out[0] else { panic!() };
    let rp = rp as u32;
    let mem = &run.m.mem.bytes;
    if mem[rp as usize] == 0 {
        let (at, len) = (word(run, rp + 4), word(run, rp + 8));
        Answer::Reply(mem[at as usize..(at + len) as usize].to_vec())
    } else {
        let case = mem[rp as usize + 4];
        let words = if case >= 2 {
            let (at, len) = (word(run, rp + 8), word(run, rp + 12));
            String::from_utf8_lossy(&mem[at as usize..(at + len) as usize]).to_string()
        } else {
            String::new()
        };
        Answer::Failed(case, words)
    }
}

fn describe(run: &mut Run<'_>, point: &[u8]) -> Vec<u8> {
    let (pp, pl) = put(run, AT, point);
    let out = run
        .call("patina.export.ext_describe", &[pp, pl])
        .expect("describe runs");
    let Val::I32(rp) = out[0] else { panic!() };
    let (at, len) = (word(run, rp as u32), word(run, rp as u32 + 4));
    run.m.mem.bytes[at as usize..(at + len) as usize].to_vec()
}

/// A reply read: its writes (`pos`, value, index) or its error's code, key and
/// argument words.
#[derive(Debug, PartialEq)]
enum Read {
    Writes(Vec<([i64; 3], u64, u64)>),
    Error(String, String, Vec<String>),
}

struct R<'b>(&'b [u8], usize);

impl R<'_> {
    fn uint(&mut self) -> u64 {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let b = self.0[self.1];
            self.1 += 1;
            v |= u64::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                return v;
            }
        }
    }
    fn int(&mut self) -> i64 {
        let v = self.uint();
        ((v >> 1) as i64) ^ -((v & 1) as i64)
    }
    fn str(&mut self) -> String {
        let n = self.uint() as usize;
        let s = String::from_utf8_lossy(&self.0[self.1..self.1 + n]).to_string();
        self.1 += n;
        s
    }
}

fn read(reply: &[u8]) -> Read {
    let mut r = R(reply, 0);
    assert_eq!((r.uint(), r.uint()), (1, 1), "version 1.1");
    let out = match r.uint() {
        0 => {
            let n = r.uint();
            let w = (0..n)
                .map(|_| ([r.int(), r.int(), r.int()], r.uint(), r.uint()))
                .collect();
            assert_eq!(r.uint(), 0, "more: none");
            Read::Writes(w)
        }
        _ => {
            let code = r.str();
            let key = r.str();
            let n = r.uint();
            let mut args = Vec::new();
            for _ in 0..n {
                let name = r.str();
                let value = match r.uint() {
                    0 => r.str(),
                    1 => r.int().to_string(),
                    other => panic!("argument kind {other}"),
                };
                args.push(format!("{name}={value}"));
            }
            Read::Error(code, key, args)
        }
    };
    assert_eq!(r.uint(), 0, "no extensions");
    assert_eq!(r.1, reply.len(), "nothing after the reply");
    out
}

fn writes(run: &mut Run<'_>, entry: &str, req: &Req) -> Vec<([i64; 3], u64, u64)> {
    let Answer::Reply(reply) = invoke(run, "enki:brush", entry, &req.bytes()) else {
        panic!("a reply")
    };
    let Read::Writes(w) = read(&reply) else {
        panic!("writes: {:?}", read(&reply))
    };
    w
}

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
    assert!(bad(&mut run, none).contains("tags 2 and 3"));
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
        read(&reply),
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
    let Read::Error(code, ..) = read(&reply) else {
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
    let Read::Error(code, key, args) = read(&reply) else {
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
