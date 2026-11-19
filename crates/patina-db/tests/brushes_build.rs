//! A `cell` brush compiled (rung 16, stage 4): an extender of the editor's
//! `enki:brush`, run here in the interpreter as the editor's kernel instance would
//! call it. The messages are Enki's brush API 1.0 (postcard), laid out field by field
//! as `enki-brush-api`'s golden tests pin them: a request is written here, and the
//! reply read. Fails without an engine.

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
}

/// An option as a stroke resolved it (`ResolvedValue`).
enum Opt {
    Int(i64),
    Blocks(Vec<u32>),
}

/// An `ApplyRequest` (1.0): the region at `min` of `size` with `values`, its cells
/// not loaded (`missing`, a bit each), the targets with their evaluation indices, the
/// options and the seed.
#[allow(clippy::too_many_arguments)]
fn request(
    min: [i32; 3],
    size: [u32; 3],
    values: &[u32],
    missing: &[u64],
    targets: &[([i32; 3], u64)],
    options: &[(&str, Opt)],
    seed: u64,
    major: u64,
) -> Vec<u8> {
    let mut w = W::default().uint(major).uint(0);
    for v in min {
        w = w.int(i64::from(v));
    }
    for v in size {
        w = w.uint(u64::from(v));
    }
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    w = w
        .uint(bytes.len() as u64)
        .raw(&bytes)
        .uint(missing.len() as u64);
    for m in missing {
        w = w.uint(*m);
    }
    w = w.uint(targets.len() as u64);
    for (pos, index) in targets {
        for v in pos {
            w = w.int(i64::from(*v));
        }
        w = w.uint(*index);
    }
    w = w.uint(options.len() as u64);
    for (id, value) in options {
        w = w.str(id);
        w = match value {
            Opt::Int(n) => w.uint(0).int(*n),
            Opt::Blocks(vs) => {
                let mut w = w.uint(5).uint(vs.len() as u64);
                for v in vs {
                    w = w.uint(u64::from(*v));
                }
                w
            }
        };
    }
    // seed, write_reach, resume (none), max_writes, value_count, extensions
    w.uint(seed)
        .byte(0)
        .byte(0)
        .uint(1 << 18)
        .uint(400)
        .uint(0)
        .0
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
    assert_eq!((r.uint(), r.uint()), (1, 0), "version 1.0");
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

fn strata() -> Option<patina_manifold::Linked> {
    let backend = backend()?;
    let src = review_backend_support::read("examples/scripts/10-scatter-brush/strata.pta");
    Some(linked(build(&backend, &[("strata.pta", &src)])))
}

/// One column at x = 0, z = 0: air at y = 0, solid (value 9) up to y = 5.
fn column(seed: u64, major: u64) -> Vec<u8> {
    let targets: Vec<([i32; 3], u64)> = (0..6).map(|y| ([0, y, 0], y as u64)).collect();
    request(
        [0, 0, 0],
        [1, 6, 1],
        &[0, 9, 9, 9, 9, 9],
        &[],
        &targets,
        &[
            ("thickness", Opt::Int(2)),
            ("bands", Opt::Blocks(vec![5, 6, 7])),
        ],
        seed,
        major,
    )
}

#[test]
fn strata_describes_its_options_from_its_settings() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    let (pp, pl) = put(&mut run, AT, b"enki:brush");
    let out = run
        .call("patina.export.ext_describe", &[pp, pl])
        .expect("describe runs");
    let Val::I32(rp) = out[0] else { panic!() };
    let (at, len) = (word(&run, rp as u32), word(&run, rp as u32 + 4));
    let got = run.m.mem.bytes[at as usize..(at + len) as usize].to_vec();
    let want = W::default()
        .uint(1)
        .uint(0) // version 1.0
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
        .uint(0) // no extensions
        .0;
    assert_eq!(got, want);
    // Another point: nothing.
    let (pp, pl) = put(&mut run, AT, b"other:point");
    let out = run.call("patina.export.ext_describe", &[pp, pl]).unwrap();
    let Val::I32(rp) = out[0] else { panic!() };
    assert_eq!(word(&run, rp as u32 + 4), 0);
}

#[test]
fn strata_paints_bands_and_leaves_air() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:strata", &column(7, 1)) else {
        panic!()
    };
    // bands[(y div 2) % 3]: y = 1 is the first band, 2 and 3 the second, 4 and 5 the
    // third. Air (y = 0) is left: no write.
    assert_eq!(
        read(&reply),
        Read::Writes(vec![
            ([0, 1, 0], 5, 1),
            ([0, 2, 0], 6, 2),
            ([0, 3, 0], 6, 3),
            ([0, 4, 0], 7, 4),
            ([0, 5, 0], 7, 5),
        ])
    );
    // It called nothing of the host: the editor's sandbox has nothing to answer.
    assert!(run.host().log.is_empty(), "{:?}", run.host().log);
}

#[test]
fn the_failures_invoke_says() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    assert_eq!(
        invoke(&mut run, "other:point", "game:strata", &column(7, 1)),
        Answer::Failed(0, String::new())
    );
    assert_eq!(
        invoke(&mut run, "enki:brush", "game:nope", &column(7, 1)),
        Answer::Failed(1, String::new())
    );
    let Answer::Failed(2, words) = invoke(&mut run, "enki:brush", "game:strata", &column(7, 2))
    else {
        panic!()
    };
    assert!(words.contains("brush API 1.x"), "{words}");
}

#[test]
fn a_target_not_loaded_or_outside_the_region_is_an_error() {
    let Some(linked) = strata() else { return };
    let mut run = Run::new(&linked, Scripted::new());
    // y = 2's chunk wasn't loaded: bit 2.
    let req = request(
        [0, 0, 0],
        [1, 6, 1],
        &[0, 9, 9, 9, 9, 9],
        &[1 << 2],
        &[([0, 1, 0], 1), ([0, 2, 0], 2)],
        &[
            ("thickness", Opt::Int(2)),
            ("bands", Opt::Blocks(vec![5, 6, 7])),
        ],
        0,
        1,
    );
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:strata", &req) else {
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
    let req = request(
        [0, 0, 0],
        [1, 6, 1],
        &[0, 9, 9, 9, 9, 9],
        &[],
        &[([3, 1, 0], 1)],
        &[
            ("thickness", Opt::Int(2)),
            ("bands", Opt::Blocks(vec![5, 6, 7])),
        ],
        0,
        1,
    );
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:strata", &req) else {
        panic!()
    };
    let Read::Error(code, ..) = read(&reply) else {
        panic!()
    };
    assert_eq!(code, "read-out-of-reach");
}

#[test]
fn a_fault_refuses_the_batch_with_its_file_and_line() {
    let Some(backend) = backend() else { return };
    let src = "brush Broken {
    let thickness: 1..8 = 3
    fn cell(at: BlockPos, now: Block) -> Block? {
        if at.y % (thickness - thickness) == 0 { return none }
        return none
    }
}
";
    let linked = linked(build(&backend, &[("broken.pta", src)]));
    let mut run = Run::new(&linked, Scripted::new());
    let req = request(
        [0, 0, 0],
        [1, 1, 1],
        &[9],
        &[],
        &[([0, 0, 0], 0)],
        &[("thickness", Opt::Int(3))],
        0,
        1,
    );
    let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:broken", &req) else {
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
    let Some(backend) = backend() else { return };
    let src = "brush Speckle {
    let bands: [Block] = [@base:stone, @base:sandstone]
    fn cell(at: BlockPos, now: Block) -> Block? {
        return bands[random(in: 0..1)]
    }
}
";
    let linked = linked(build(&backend, &[("speckle.pta", src)]));
    let wide = |seed: u64| {
        let targets: Vec<([i32; 3], u64)> = (0..64).map(|x| ([x, 0, 0], x as u64)).collect();
        request(
            [0, 0, 0],
            [64, 1, 1],
            &[9; 64],
            &[],
            &targets,
            &[("bands", Opt::Blocks(vec![5, 6]))],
            seed,
            1,
        )
    };
    let mut answers = Vec::new();
    for seed in [7, 7, 8] {
        let mut run = Run::new(&linked, Scripted::new());
        let Answer::Reply(reply) = invoke(&mut run, "enki:brush", "game:speckle", &wide(seed))
        else {
            panic!()
        };
        let Read::Writes(w) = read(&reply) else {
            panic!()
        };
        answers.push(w.iter().map(|(_, v, _)| *v).collect::<Vec<_>>());
    }
    assert_eq!(answers[0], answers[1], "the same stroke draws the same");
    assert_ne!(answers[0], answers[2], "another stroke draws otherwise");
    assert!(
        answers[0].contains(&5) && answers[0].contains(&6),
        "{:?}",
        answers[0]
    );
    // Its descriptor asks for the seed.
    let mut run = Run::new(&linked, Scripted::new());
    let (pp, pl) = put(&mut run, AT, b"enki:brush");
    let out = run.call("patina.export.ext_describe", &[pp, pl]).unwrap();
    let Val::I32(rp) = out[0] else { panic!() };
    let (at, len) = (word(&run, rp as u32), word(&run, rp as u32 + 4));
    let d = &run.m.mem.bytes[at as usize..(at + len) as usize];
    assert_eq!(d[d.len() - 2], 1, "needs_seed");
}
