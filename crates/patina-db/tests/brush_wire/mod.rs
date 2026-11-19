//! Enki's brush API 1.1 on the wire (postcard), for the brush tests: a request
//! written field by field as `enki-brush-api`'s golden tests (`wire.rs`) lay it out,
//! the extender's `describe` and `invoke` called in the interpreter, and the reply
//! read.
#![allow(dead_code)]

use patina_interp::Val;

use super::review_backend_support::Run;

/// Where the test puts the call's words and bytes.
pub const AT: u32 = 3 << 20;

/// A postcard writer.
#[derive(Default)]
pub struct W(pub Vec<u8>);

impl W {
    pub fn uint(mut self, mut v: u64) -> Self {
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
    pub fn int(self, v: i64) -> Self {
        self.uint(((v << 1) ^ (v >> 63)) as u64)
    }
    pub fn byte(mut self, b: u8) -> Self {
        self.0.push(b);
        self
    }
    pub fn raw(mut self, b: &[u8]) -> Self {
        self.0.extend_from_slice(b);
        self
    }
    pub fn str(self, s: &str) -> Self {
        self.uint(s.len() as u64).raw(s.as_bytes())
    }
    /// `engine.plain` with its `text` argument.
    pub fn plain(self, text: &str) -> Self {
        self.str("engine.plain")
            .uint(1)
            .str("text")
            .uint(0)
            .str(text)
    }
    /// An extension: its tag, then its payload as bytes.
    pub fn ext(self, tag: u64, payload: &[u8]) -> Self {
        self.uint(tag).uint(payload.len() as u64).raw(payload)
    }
}

/// `NAMED_VALUES` (tag 2): the named blocks' values.
pub fn named_values(values: &[u32]) -> Vec<u8> {
    let mut w = W::default().uint(values.len() as u64);
    for v in values {
        w = w.uint(u64::from(*v));
    }
    w.0
}

/// `VALUE_TYPES` (tag 3): (value, type) pairs, as given.
pub fn value_types(pairs: &[(u32, u32)]) -> Vec<u8> {
    let mut w = W::default().uint(pairs.len() as u64);
    for (v, t) in pairs {
        w = w.uint(u64::from(*v)).uint(u64::from(*t));
    }
    w.0
}

/// An option as a stroke resolved it (`ResolvedValue`).
pub enum Opt {
    Int(i64),
    Float(f64),
    Block(u32),
    Blocks(Vec<u32>),
    /// The stroke's blueprint numbers.
    Blueprints(Vec<u32>),
}

/// An `ApplyRequest`: the region at `min` of `size` with `values`, its cells not
/// loaded (`missing`, a bit each), the targets with their evaluation indices, the
/// options, the seed, and its extensions (by default the named blocks' values and the
/// call's types).
pub struct Req {
    pub major: u64,
    pub min: [i32; 3],
    pub size: [u32; 3],
    pub values: Vec<u32>,
    pub missing: Vec<u64>,
    pub targets: Vec<([i32; 3], u64)>,
    pub options: Vec<(&'static str, Opt)>,
    pub seed: u64,
    pub resume: Option<Vec<u8>>,
    pub exts: Vec<(u64, Vec<u8>)>,
}

impl Req {
    /// A row of cells along x from 0, a target each (its index its x), with the
    /// named blocks' `named` values and the call's `types`.
    pub fn row(values: &[u32], named: &[u32], types: &[(u32, u32)]) -> Req {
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

    pub fn option(mut self, id: &'static str, value: Opt) -> Req {
        self.options.push((id, value));
        self
    }

    pub fn bytes(&self) -> Vec<u8> {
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
                Opt::Float(x) => w.uint(1).raw(&x.to_le_bytes()),
                Opt::Block(v) => w.uint(3).uint(u64::from(*v)),
                Opt::Blocks(vs) | Opt::Blueprints(vs) => {
                    let tag = if matches!(value, Opt::Blocks(_)) {
                        5
                    } else {
                        6
                    };
                    let mut w = w.uint(tag).uint(vs.len() as u64);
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
pub enum Answer {
    Reply(Vec<u8>),
    Failed(u8, String),
}

pub fn put(run: &mut Run<'_>, at: u32, bytes: &[u8]) -> (Val, Val) {
    run.m.mem.ensure(at + bytes.len() as u32 + 8);
    run.m.mem.write(at, bytes).unwrap();
    (Val::I32(at as i32), Val::I32(bytes.len() as i32))
}

pub fn word(run: &Run<'_>, at: u32) -> u32 {
    let b = &run.m.mem.bytes[at as usize..at as usize + 4];
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

pub fn invoke(run: &mut Run<'_>, point: &str, entry: &str, input: &[u8]) -> Answer {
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

pub fn describe(run: &mut Run<'_>, point: &[u8]) -> Vec<u8> {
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
pub enum Read {
    Writes(Vec<([i64; 3], u64, u64)>),
    Error(String, String, Vec<String>),
}

pub struct R<'b>(pub &'b [u8], pub usize);

impl R<'_> {
    pub fn uint(&mut self) -> u64 {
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
    pub fn int(&mut self) -> i64 {
        let v = self.uint();
        ((v >> 1) as i64) ^ -((v & 1) as i64)
    }
    pub fn str(&mut self) -> String {
        let n = self.uint() as usize;
        let s = String::from_utf8_lossy(&self.0[self.1..self.1 + n]).to_string();
        self.1 += n;
        s
    }
}

pub fn read_reply(reply: &[u8]) -> Read {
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

pub fn writes(run: &mut Run<'_>, entry: &str, req: &Req) -> Vec<([i64; 3], u64, u64)> {
    let Answer::Reply(reply) = invoke(run, "enki:brush", entry, &req.bytes()) else {
        panic!("a reply")
    };
    let Read::Writes(w) = read_reply(&reply) else {
        panic!("writes: {:?}", read_reply(&reply))
    };
    w
}

/// `TRAIT_SETS` (tag 5): each listed trait's values, as given.
pub fn trait_sets(sets: &[&[u32]]) -> Vec<u8> {
    let mut w = W::default().uint(sets.len() as u64);
    for set in sets {
        w = w.uint(set.len() as u64);
        for v in *set {
            w = w.uint(u64::from(*v));
        }
    }
    w.0
}

/// A column of the area: x, z, and its top (y, block, slope in degrees).
pub type Column = (i32, i32, Option<(i32, u32, Option<u8>)>);

/// `AREA` (tag 6): the columns, as given.
pub fn area(columns: &[Column]) -> Vec<u8> {
    let mut w = W::default().uint(columns.len() as u64);
    for (x, z, top) in columns {
        w = w.int(i64::from(*x)).int(i64::from(*z));
        w = match top {
            None => w.byte(0),
            Some((y, block, slope)) => {
                let w = w.byte(1).int(i64::from(*y)).uint(u64::from(*block));
                match slope {
                    None => w.byte(0),
                    Some(s) => w.byte(1).byte(*s),
                }
            }
        };
    }
    w.0
}

/// A blueprint placed: its number, its place, its turns and its emission index.
pub type Placed = (u64, [i64; 3], u8, u64);

/// An area call's reply read: its cell writes and placements, or its error's code,
/// key and argument words.
#[derive(Debug, PartialEq)]
pub enum Stroke {
    Done {
        writes: Vec<([i64; 3], u64, u64)>,
        placed: Vec<Placed>,
    },
    Error(String, String, Vec<String>),
}

pub fn read_stroke(reply: &[u8]) -> Stroke {
    let mut r = R(reply, 0);
    assert_eq!((r.uint(), r.uint()), (1, 1), "version 1.1");
    if r.uint() != 0 {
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
        assert_eq!(r.uint(), 0, "no extensions");
        assert_eq!(r.1, reply.len(), "nothing after the reply");
        return Stroke::Error(code, key, args);
    }
    let n = r.uint();
    let writes = (0..n)
        .map(|_| ([r.int(), r.int(), r.int()], r.uint(), r.uint()))
        .collect();
    assert_eq!(r.uint(), 0, "more: none");
    let mut placed = Vec::new();
    let exts = r.uint();
    for _ in 0..exts {
        let tag = r.uint();
        let len = r.uint() as usize;
        assert_eq!(tag, 7, "only PLACEMENTS");
        let end = r.1 + len;
        let k = r.uint();
        for _ in 0..k {
            let number = r.uint();
            let at = [r.int(), r.int(), r.int()];
            let turns = r.0[r.1];
            r.1 += 1;
            placed.push((number, at, turns, r.uint()));
        }
        assert_eq!(r.1, end, "the tag's length");
    }
    assert_eq!(r.1, reply.len(), "nothing after the reply");
    Stroke::Done { writes, placed }
}
