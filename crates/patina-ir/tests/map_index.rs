//! A map's index (`patina_ir::maps`, perf-opt-1 fix 2), run by the interpreter on
//! the map functions alone: rows put in, looked up, replaced and taken out by key,
//! for each kind of key, against a list that says where each key is. Every lookup
//! answers what looking through the rows answers, across the threshold below which
//! there is no index, the lookups before one is made, rows added since it was made,
//! new rows that take it with them and a cut that drops it.

use patina_interp::{Host, Machine, Memory, Reply, Trap, Val};
use patina_ir::maps::{self, HEADER, INDEX_AT, READ_AT, SCANNED_AT};
use patina_ir::{Callee, Module, ValTy, runtime};

/// The heap: a bump allocator from the module's heap base.
struct Heap {
    next: u32,
}

impl Host for Heap {
    fn call(
        &mut self,
        mem: &mut Memory,
        callee: &Callee,
        args: &[Val],
        _results: &[ValTy],
    ) -> Result<Reply, Trap> {
        match callee {
            Callee::Func(name) if name == runtime::ALLOC => {
                let (size, align) = (args[0].i32() as u32, args[1].i32() as u32);
                let at = self.next.div_ceil(align) * align;
                self.next = at + size;
                mem.ensure(self.next + 64);
                Ok(Reply::Values(vec![Val::I32(at as i32)]))
            }
            other => Err(Trap::Host(format!("no host for {other:?}"))),
        }
    }
}

fn module() -> Module {
    let mut m = Module::new();
    m.functions.extend(
        runtime::functions()
            .into_iter()
            .filter(|f| f.name == runtime::STR_EQ),
    );
    m.functions.extend(maps::functions());
    m
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Int,
    Text,
    Narrowed,
}

impl Kind {
    fn stride(self) -> i32 {
        match self {
            Kind::Int => 16,
            Kind::Text => 24,
            Kind::Narrowed => 48,
        }
    }
    fn find(self) -> &'static str {
        match self {
            Kind::Int => maps::FIND,
            Kind::Text => maps::FIND_TEXT,
            Kind::Narrowed => maps::FIND_NARROWED,
        }
    }
}

/// A map being driven, and the keys it holds in order.
struct Map<'m> {
    kind: Kind,
    m: Machine<'m, Heap>,
    rows: i32,
    n: i32,
    keys: Vec<u64>,
    /// A string key's bytes, by key, once written.
    texts: std::collections::BTreeMap<u64, (i32, i32)>,
}

impl<'m> Map<'m> {
    fn new(module: &'m Module, kind: Kind) -> Self {
        let m = Machine::new(module, Heap { next: 0 });
        let base = m.heap_base();
        let mut m = m;
        m.host.next = base;
        m.fuel = u64::MAX;
        Map {
            kind,
            m,
            rows: 0,
            n: 0,
            keys: Vec::new(),
            texts: Default::default(),
        }
    }

    fn alloc(&mut self, size: u32) -> u32 {
        let at = self.m.host.next.div_ceil(8) * 8;
        self.m.host.next = at + size;
        self.m.mem.ensure(self.m.host.next + 64);
        at
    }

    /// `key` as the find function's arguments.
    fn key_args(&mut self, key: u64) -> Vec<Val> {
        match self.kind {
            Kind::Int => vec![Val::I64(key as i64)],
            Kind::Text => {
                // Each lookup makes the key's bytes anew: a key is found by its bytes,
                // not by where they are. Lengths 1 to 23, so both the eight-byte and
                // the byte-by-byte halves of the hash run.
                let text = format!("k{key}{}", "x".repeat((key % 17) as usize));
                let at = self.alloc(text.len() as u32);
                self.m.mem.write(at, text.as_bytes()).unwrap();
                self.texts.insert(key, (at as i32, text.len() as i32));
                vec![Val::I32(at as i32), Val::I32(text.len() as i32)]
            }
            Kind::Narrowed => vec![
                Val::I64((key >> 3) as i64 ^ 0x5555),
                Val::I64(key.wrapping_mul(0x9E37_79B9) as i64),
            ],
        }
    }

    fn find(&mut self, key: u64) -> i32 {
        let mut args = vec![
            Val::I32(self.rows),
            Val::I32(self.n),
            Val::I32(self.kind.stride()),
        ];
        args.extend(self.key_args(key));
        self.m.call(self.kind.find(), &args).unwrap()[0].i32()
    }

    fn room(&mut self, extra: i32) {
        let args = [
            Val::I32(self.rows),
            Val::I32(self.n),
            Val::I32(self.kind.stride()),
            Val::I32(extra),
        ];
        self.rows = self.m.call(maps::ROOM, &args).unwrap()[0].i32();
    }

    /// `m[key] = value`.
    fn put(&mut self, key: u64, value: i64) {
        let at = self.find(key);
        let want = self
            .keys
            .iter()
            .position(|k| *k == key)
            .map_or(-1, |i| i as i32);
        assert_eq!(at, want, "{:?}: put({key}) found the wrong row", self.kind);
        let row = if at >= 0 {
            self.room(0);
            at
        } else {
            self.room(1);
            let row = self.n;
            let addr = (self.rows + row * self.kind.stride()) as u32;
            match self.kind {
                Kind::Int => {
                    self.m
                        .mem
                        .store(patina_ir::MemTy::I64, addr, Val::I64(key as i64))
                        .unwrap();
                }
                Kind::Text => {
                    let (p, len) = self.texts[&key];
                    self.m
                        .mem
                        .store(patina_ir::MemTy::I32, addr, Val::I32(p))
                        .unwrap();
                    self.m
                        .mem
                        .store(patina_ir::MemTy::I32, addr + 8, Val::I32(len))
                        .unwrap();
                }
                Kind::Narrowed => {
                    let a = self.key_args(key);
                    self.m
                        .mem
                        .store(patina_ir::MemTy::I64, addr + 8, a[0])
                        .unwrap();
                    self.m
                        .mem
                        .store(patina_ir::MemTy::I64, addr + 16, a[1])
                        .unwrap();
                }
            }
            self.n += 1;
            self.keys.push(key);
            row
        };
        let value_at = (self.rows + row * self.kind.stride() + self.kind.stride() - 8) as u32;
        self.m
            .mem
            .store(patina_ir::MemTy::I64, value_at, Val::I64(value))
            .unwrap();
    }

    fn get(&mut self, key: u64) -> Option<i64> {
        let at = self.find(key);
        let want = self
            .keys
            .iter()
            .position(|k| *k == key)
            .map_or(-1, |i| i as i32);
        assert_eq!(at, want, "{:?}: get({key}) found the wrong row", self.kind);
        (at >= 0).then(|| {
            let addr = (self.rows + at * self.kind.stride() + self.kind.stride() - 8) as u32;
            self.m.mem.load(patina_ir::MemTy::I64, addr).unwrap().i64()
        })
    }

    fn remove(&mut self, key: u64) {
        let at = self.find(key);
        let want = self
            .keys
            .iter()
            .position(|k| *k == key)
            .map_or(-1, |i| i as i32);
        assert_eq!(
            at, want,
            "{:?}: remove({key}) found the wrong row",
            self.kind
        );
        if at < 0 {
            return;
        }
        let args = [
            Val::I32(self.rows),
            Val::I32(self.n),
            Val::I32(self.kind.stride()),
            Val::I32(at),
        ];
        self.rows = self.m.call(maps::CUT, &args).unwrap()[0].i32();
        self.n -= 1;
        self.keys.remove(at as usize);
    }

    /// A loop begins reading the rows: the next change is made in new ones.
    fn read_by_a_loop(&mut self) {
        if self.rows != 0 {
            let at = (self.rows - HEADER) as u32 + READ_AT;
            self.m
                .mem
                .store(patina_ir::MemTy::I32, at, Val::I32(1))
                .unwrap();
        }
    }

    fn header(&self, at: u32) -> i32 {
        if self.rows == 0 {
            return 0;
        }
        let addr = (self.rows - HEADER) as u32 + at;
        self.m.mem.load(patina_ir::MemTy::I32, addr).unwrap().i32()
    }
}

/// A small xorshift: the same draws every run.
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn churn(kind: Kind, keys: u64, steps: usize) {
    let module = module();
    let mut map = Map::new(&module, kind);
    let mut d = Draws(0x1234_5678_9ABC_DEF1 ^ keys);
    let mut values = std::collections::BTreeMap::new();
    let mut indexed = false;
    for step in 0..steps {
        let key = d.next() % keys;
        match d.next() % 16 {
            0..=6 => {
                let v = step as i64;
                map.put(key, v);
                values.insert(key, v);
            }
            7..=12 => assert_eq!(map.get(key), values.get(&key).copied(), "{kind:?} {key}"),
            13 | 14 => {
                map.remove(key);
                values.remove(&key);
            }
            _ => map.read_by_a_loop(),
        }
        indexed |= map.header(INDEX_AT) != 0;
    }
    assert!(indexed || keys < 8, "{kind:?}: an index was made");
    // The rows are the keys in the order they were put in, whatever the index did.
    for (i, key) in map.keys.clone().iter().enumerate() {
        assert_eq!(map.find(*key), i as i32);
    }
}

#[test]
fn int_keys_are_found_where_they_are() {
    for keys in [5, 8, 9, 40, 600] {
        churn(Kind::Int, keys, 4_000);
    }
}

#[test]
fn string_keys_are_found_by_their_bytes() {
    for keys in [6, 9, 120] {
        churn(Kind::Text, keys, 2_500);
    }
}

#[test]
fn narrowed_keys_are_found_by_their_lasting_id() {
    for keys in [7, 10, 200] {
        churn(Kind::Narrowed, keys, 2_500);
    }
}

#[test]
fn a_lookup_or_two_makes_no_index() {
    let module = module();
    let mut map = Map::new(&module, Kind::Int);
    for k in 0..100 {
        map.put(k, k as i64);
    }
    // Putting 100 keys looked through rows until it had looked at twice the map.
    let fresh = |map: &mut Map| {
        let at = (map.rows - HEADER) as u32;
        map.m
            .mem
            .store(patina_ir::MemTy::I32, at + INDEX_AT, Val::I32(0))
            .unwrap();
        map.m
            .mem
            .store(patina_ir::MemTy::I32, at + SCANNED_AT, Val::I32(0))
            .unwrap();
    };
    fresh(&mut map);
    assert_eq!(map.get(99), Some(99));
    assert_eq!(map.header(INDEX_AT), 0, "one lookup looks through");
    assert_eq!(map.header(SCANNED_AT), 100);
    assert_eq!(map.get(50), Some(50));
    assert_eq!(map.header(INDEX_AT), 0, "two look through");
    assert_eq!(map.get(98), Some(98));
    assert_eq!(map.header(INDEX_AT), 0, "still under twice the rows");
    assert_eq!(map.get(0), Some(0));
    assert_ne!(map.header(INDEX_AT), 0, "past twice the rows: an index");
    assert_eq!(map.get(77), Some(77));
    // A cut drops it; the rows after it moved.
    map.remove(10);
    assert_eq!(map.header(INDEX_AT), 0);
    assert_eq!(map.get(77), Some(77));
}

#[test]
fn new_rows_take_the_index_with_them() {
    let module = module();
    let mut map = Map::new(&module, Kind::Int);
    for k in 0..64 {
        map.put(k * 7, k as i64);
    }
    for k in 0..64 {
        map.get(k * 7);
    }
    let index = map.header(INDEX_AT);
    assert_ne!(index, 0);
    let before = map.rows;
    map.read_by_a_loop();
    map.put(1_000, 1);
    assert_ne!(map.rows, before, "a loop reads the old rows: new ones");
    assert_eq!(map.header(INDEX_AT), index, "the index moved with the rows");
    for k in 0..64 {
        assert_eq!(map.get(k * 7), Some(k as i64));
    }
    assert_eq!(map.get(1_000), Some(1));
}
