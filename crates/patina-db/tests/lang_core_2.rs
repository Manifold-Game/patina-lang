//! lang-core-2: data structures, compiled. Each mod is built from strings through
//! every stage against Manifold's real host bundle and its linked module run on a
//! scripted host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

fn seen(n: i64) -> Vec<u8> {
    Bytes::default().int(n).done()
}

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

// ---- stage 1: lists as values in a run (C01) --------------------------------------

const IN_A_RUN: &str = "struct Fruit {
    name: string
    stock: int
}

component Lists {
    var out = 0

    fn digits(xs: [int]) -> int {
        var s = 0
        for x in xs { s = s * 10 + x }
        return s
    }

    on use(other) {
        var xs = [4, 1, 3]
        let copy = xs
        xs[0] = 2
        xs[1] += 5
        xs.insert(9, at: 1)
        let gone = xs.remove(at: 3) ?? 0
        let fruit = [Fruit(name: \"pear\", stock: 1), Fruit(name: \"fig\", stock: 2), Fruit(name: \"apple\", stock: 3)]
        // xs = [2, 9, 6]; copy = [4, 1, 3]; by name: apple 3, fig 2, pear 1.
        out = digits(xs) * 1000000 + digits(copy) * 1000 + digits(fruit.sort_by(f => f.name).map(f => f.stock))
        out += (xs[5] ?? 7) * 10000000000 + gone * 100000000000
    }
}
";

#[test]
fn lists_in_a_run_compiled() {
    let Some(_) = backend() else { return };
    let want = 296 * 1_000_000 + 413 * 1000 + 321 + 7 * 10_000_000_000 + 3 * 100_000_000_000;
    assert_eq!(used(IN_A_RUN, "Lists", "lists", seen(0)), seen(want));
}

// ---- stage 2: lists kept in component vars (C01) ----------------------------------

use patina_host::Value;

fn kind(v: &Value) -> String {
    match v {
        Value::Variant(n, None) => n.clone(),
        Value::Variant(n, Some(inner)) if n == "Record" => {
            let fields: Vec<String> = items(inner)
                .iter()
                .map(|f| format!("{}: {}", text(at(f, "name")), kind(at(f, "kind"))))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Variant(n, Some(inner)) => format!("{n}({})", kind(inner)),
        other => format!("{other:?}"),
    }
}

/// The element defaults part `local` declares: each var's path and its records'
/// starting bytes.
fn element_defaults(decls: &Value, local: &str) -> Vec<(String, Vec<u8>)> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return items(at(c, "element_defaults"))
                    .iter()
                    .map(|e| {
                        let bytes = match at(e, "value") {
                            Value::Bytes(b) => b.clone(),
                            Value::List(l) => l.iter().map(|x| uint(x) as u8).collect(),
                            other => panic!("bytes wanted: {other:?}"),
                        };
                        (text(at(e, "path")).to_string(), bytes)
                    })
                    .collect();
            }
        }
    }
    panic!("no part `{local}` declared");
}

const KEPT: &str = "struct Spot {
    x: int
    tag: string
    tries: int = 3
}

component Kept {
    var nums: [int] = [1, 2]
    var spots: [Spot] = []
    var grid: [[int]] = []
    var names: [string] = []
    var other: [int] = []
    var queue: [Player] = []

    on use(by) {
        nums.add(nums.count + 10)
        nums[0] += 5
        // Two vars that share rows: each grows its own, `nums` where its rows
        // end the heap, `other` by a copy.
        other = nums
        nums.add(7)
        other.add(8)
        spots.add(Spot(x: nums.count, tag: \"t\"))
        grid.add(nums)
        names.insert(\"n\", at: 0)
    }
}
";

/// A list var is the engine's `List` of its items' kind, with a player's role at
/// the list's own path and a struct's defaults as its element default.
#[test]
fn a_list_var_is_declared_as_the_engines_list() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("kept.pta", KEPT)]));
    let decls = declared(&backend, &linked);
    let schema: Vec<(String, String)> = schema_of(&decls, "kept")
        .iter()
        .map(|(n, k)| (n.clone(), kind(k)))
        .collect();
    let want = [
        ("nums", "List(I64)"),
        ("spots", "List({x: I64, tag: String, tries: I64})"),
        ("grid", "List(List(I64))"),
        ("names", "List(String)"),
        ("other", "List(I64)"),
        ("queue", "List({hi: U64, lo: U64})"),
    ];
    for (name, k) in want {
        assert!(
            schema.contains(&(name.to_string(), k.to_string())),
            "{name}: {k} in {schema:?}"
        );
    }
    let mut roles = Vec::new();
    for r in items(at(&decls, "script.field_roles")) {
        let role = match at(r, "role") {
            Value::Variant(n, _) => n.clone(),
            other => format!("{other:?}"),
        };
        roles.push((text(at(r, "field")).to_string(), role));
    }
    assert!(
        roles.contains(&("queue".into(), "Player".into())),
        "{roles:?}"
    );
    // `Spot { x: 0, tag: \"\", tries: 3 }`.
    let spot = Bytes::default().int(0).text("").int(3).done();
    assert_eq!(
        element_defaults(&decls, "kept"),
        [("spots".to_string(), spot)]
    );
    // `nums` starts as `[1, 2]`; the rest empty.
    let start = Bytes::default()
        .uint(2)
        .int(1)
        .int(2)
        .uint(0)
        .uint(0)
        .uint(0)
        .uint(0)
        .uint(0)
        .done();
    assert_eq!(default_of(&decls, "kept"), start);
}

/// What `Kept`'s part holds, read back.
#[derive(Debug, PartialEq)]
struct Lists {
    nums: Vec<i64>,
    spots: Vec<(i64, String, i64)>,
    grid: Vec<Vec<i64>>,
    names: Vec<String>,
    other: Vec<i64>,
    queue: usize,
}

fn read_lists(b: &[u8]) -> Lists {
    let mut at = 0usize;
    let var = |b: &[u8], at: &mut usize| -> u64 {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let x = b[*at];
            *at += 1;
            v |= u64::from(x & 0x7f) << shift;
            shift += 7;
            if x & 0x80 == 0 {
                return v;
            }
        }
    };
    let int = |b: &[u8], at: &mut usize| -> i64 {
        let u = var(b, at);
        ((u >> 1) as i64) ^ -((u & 1) as i64)
    };
    let text = |b: &[u8], at: &mut usize| -> String {
        let n = var(b, at) as usize;
        let s = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
        *at += n;
        s
    };
    let ints = |b: &[u8], at: &mut usize| -> Vec<i64> {
        let n = var(b, at);
        (0..n).map(|_| int(b, at)).collect()
    };
    let nums = ints(b, &mut at);
    let n = var(b, &mut at);
    let spots = (0..n)
        .map(|_| (int(b, &mut at), text(b, &mut at), int(b, &mut at)))
        .collect();
    let n = var(b, &mut at);
    let grid = (0..n).map(|_| ints(b, &mut at)).collect();
    let n = var(b, &mut at);
    let names = (0..n).map(|_| text(b, &mut at)).collect();
    let other = ints(b, &mut at);
    let queue = var(b, &mut at) as usize;
    assert_eq!(at, b.len(), "the whole part read: {b:?}");
    Lists {
        nums,
        spots,
        grid,
        names,
        other,
        queue,
    }
}

/// A list var through two runs: each run reads it from its part, changes it and
/// writes it back; two vars that shared rows each kept their own.
#[test]
fn a_list_var_is_kept_from_run_to_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("kept.pta", KEPT)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("kept")), default_of(&decls, "kept"));
    let mut run = Run::new(&linked, h);
    run.dispatch("Kept", "use", (4, 40), (5, 50)).unwrap();
    let first = read_lists(&run.host().parts[&(4, part("kept"))].clone());
    assert_eq!(
        first,
        Lists {
            nums: vec![6, 2, 12, 7],
            spots: vec![(4, "t".into(), 3)],
            grid: vec![vec![6, 2, 12, 7]],
            names: vec!["n".into()],
            other: vec![6, 2, 12, 8],
            queue: 0,
        }
    );
    run.dispatch("Kept", "use", (4, 40), (5, 50)).unwrap();
    let second = read_lists(&run.host().parts[&(4, part("kept"))].clone());
    assert_eq!(
        second,
        Lists {
            nums: vec![11, 2, 12, 7, 14, 7],
            spots: vec![(4, "t".into(), 3), (6, "t".into(), 3)],
            grid: vec![vec![6, 2, 12, 7], vec![11, 2, 12, 7, 14, 7]],
            names: vec!["n".into(), "n".into()],
            other: vec![11, 2, 12, 7, 14, 8],
            queue: 0,
        }
    );
}

const FOES: &str = "component Watch {
    var foes: [Entity] = []
    var seen = 0

    on use(by) {
        seen = foes.count
    }
}
";

/// An entity that is gone drops out of a list kept in a var as the run reads it
/// (dec:682); the rest are found again by their lasting ids, and the list written
/// back holds them alone.
#[test]
fn a_gone_entity_drops_out_of_a_kept_list() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", FOES)]));
    let mut h = Scripted::new();
    h.server = true;
    // Three kept: lasting ids 1001, 1002 (gone) and 1003, by stale handles.
    let mut start = Bytes::default().uint(3);
    for (handle, id) in [(11u64, 1001u64), (12, 1002), (13, 1003)] {
        start = start.uint(handle).uint(id);
    }
    h.parts.insert((4, part("watch")), start.int(0).done());
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let found = match args[0].i64() {
            1001 => Some(111u64),
            1003 => Some(113),
            _ => None,
        };
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(found.is_some()));
        cx.u64(rp + 16, found.unwrap_or(0));
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![patina_interp::Val::I64(100)])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Watch", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("watch"))].clone();
    let want = Bytes::default()
        .uint(2)
        .uint(111)
        .uint(1001)
        .uint(113)
        .uint(1003)
        .int(2)
        .done();
    assert_eq!(after, want, "two found again, the gone one left out");
}

const COUNTS: &str = "component Counts {
    var nums: [int] = []
    var seen = 0

    on use(by) {
        seen = nums.count
    }

    pub fn grow() {
        nums.add(nums.count)
    }
}
";

/// What a list var costs a run, in the machine's steps (the interpreter's, which
/// count the module's instructions, not the engine's fuel): read whole as the run
/// starts and, the run having changed its part, written whole as it ends. Under a
/// hundred steps an item at 1,000 items (docs/limits.md).
#[test]
fn what_a_list_var_costs_a_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("counts.pta", COUNTS)]));
    let steps = |n: u64| -> u64 {
        let mut h = Scripted::new();
        let mut b = Bytes::default().uint(n);
        for i in 0..n {
            b = b.int(i as i64);
        }
        h.parts.insert((4, part("counts")), b.int(-1).done());
        let mut run = Run::new(&linked, h);
        let before = run.m.fuel;
        run.dispatch("Counts", "use", (4, 40), (5, 50)).unwrap();
        before - run.m.fuel
    };
    let each = (steps(1000) - steps(0)) / 1000;
    eprintln!("a list var of 1,000 ints: {each} steps an item, read and written back");
    assert!(each <= 100, "{each} steps an item");
}

const ONLY_ADD: &str = "component Queue {
    var queue: [int] = []

    on use(by) {
        queue.add(5)
        queue.insert(4, at: 0)
    }
}
";

/// A run whose only changes to a list var are `add` and `insert` writes the var
/// back.
#[test]
fn a_list_changed_only_by_add_is_written_back() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("queue.pta", ONLY_ADD)]));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("queue")), Bytes::default().uint(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Queue", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("queue"))].clone();
    assert_eq!(after, Bytes::default().uint(2).int(4).int(5).done());
}

// ---- stage 4: maps as values (C03) -------------------------------------------------

const TALLY: &str = "enum Side { left, right }

component Tally {
    var by_side: [Side: int] = [:]
    var scores: [string: int] = [:]
    var seen: [Player: int] = [:]
    var out = 0

    on use(by) {
        by_side[.left, or: 0] += 1
        by_side[.right, or: 10] += 2
        scores[\"a\", or: 0] += 5
        var local: [int: int] = [:]
        local[3] = 4
        let copy = local
        local[3] = 9
        out = (copy[3] ?? 0) * 10 + (local[3] ?? 0) + by_side.count * 100
    }
}
";

/// Maps through a component's part and in a run, compiled: enum keys kept as the
/// engine's list of `{ key, value }` (a case by its place), `or:` and `+=` on a
/// var's map, a local map and its copy; a player key has its role.
#[test]
fn maps_as_values_compiled() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tally.pta", TALLY)]));
    let decls = declared(&backend, &linked);
    let mut roles = Vec::new();
    for r in items(at(&decls, "script.field_roles")) {
        let role = match at(r, "role") {
            Value::Variant(n, _) => n.clone(),
            other => format!("{other:?}"),
        };
        roles.push((text(at(r, "field")).to_string(), role));
    }
    assert!(
        roles.contains(&("seen.key".into(), "Player".into())),
        "{roles:?}"
    );
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("tally")), default_of(&decls, "tally"));
    let mut run = Run::new(&linked, h);
    for _ in 0..2 {
        run.dispatch("Tally", "use", (4, 40), (5, 50)).unwrap();
    }
    let after = run.host().parts[&(4, part("tally"))].clone();
    let want = Bytes::default()
        // by_side: left 2, right 14.
        .uint(2)
        .uint(0)
        .int(2)
        .uint(1)
        .int(14)
        // scores: a 10.
        .uint(1)
        .text("a")
        .int(10)
        // seen: none.
        .uint(0)
        // out: the copy kept 4, the local 9, two sides.
        .int(40 + 9 + 200)
        .done();
    assert_eq!(after, want);
}

// ---- stage 5: maps holding maps and lists, kept (C03) -----------------------------

const NESTED: &str = "struct Tally {
    count: int
    kind: string
    tries: int = 3
}

component Nested {
    var nested: [int: [string: Tally]] = [:]
    var lists: [string: [int]] = [:]

    on use(by) {
        var inner = nested[1] ?? [:]
        inner[\"a\"] = Tally(count: inner.count + 1, kind: \"k\")
        nested[1] = inner
        var xs = lists[\"x\"] ?? []
        xs.add(xs.count)
        lists[\"x\"] = xs
    }
}
";

/// Maps that hold maps and lists, kept in vars: declared as the engine's lists of
/// records nested, a struct's defaults at the nested map's path, and read and
/// written whole from run to run.
#[test]
fn nested_maps_are_kept_from_run_to_run() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("nested.pta", NESTED)]));
    let decls = declared(&backend, &linked);
    let schema: Vec<(String, String)> = schema_of(&decls, "nested")
        .iter()
        .map(|(n, k)| (n.clone(), kind(k)))
        .collect();
    assert!(
        schema.contains(&(
            "nested".into(),
            "List({key: I64, value: List({key: String, value: {count: I64, kind: String, tries: I64}})})"
                .into()
        )),
        "{schema:?}"
    );
    assert!(
        schema.contains(&(
            "lists".into(),
            "List({key: String, value: List(I64)})".into()
        )),
        "{schema:?}"
    );
    // `{ key: \"\", value: Tally { count: 0, kind: \"\", tries: 3 } }` at the nested
    // map's path.
    let record = Bytes::default().text("").int(0).text("").int(3).done();
    assert_eq!(
        element_defaults(&decls, "nested"),
        [("nested.value".to_string(), record)]
    );
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("nested")), default_of(&decls, "nested"));
    let mut run = Run::new(&linked, h);
    for _ in 0..2 {
        run.dispatch("Nested", "use", (4, 40), (5, 50)).unwrap();
    }
    let after = run.host().parts[&(4, part("nested"))].clone();
    let want = Bytes::default()
        // nested: 1 -> { a: Tally { count 2 (the second run's: one entry and one),
        // k, 3 } }
        .uint(1)
        .int(1)
        .uint(1)
        .text("a")
        .int(2)
        .text("k")
        .int(3)
        // lists: x -> [0, 1]
        .uint(1)
        .text("x")
        .uint(2)
        .int(0)
        .int(1)
        .done();
    assert_eq!(after, want);
}

// ---- stage 6: a thing kept in a var (C19) ------------------------------------------

const THINGS: &str = "trait Hot {
    fn heat() -> int
}

component Stove: Hot {
    fn heat() -> int {
        return 3
    }
}

component Watch {
    var kept: Hot? = none
    var seen = 0

    on use(by) {
        if let k = kept {
            seen = 1
        } else {
            seen = 2
        }
        kept = kept
    }
}
";

/// A thing kept in a var is the engine's `Option` of an enum, an entity's offer and
/// reference or a block's offer and cell; read again it is the same thing, or
/// `none` once its entity is gone (dec:1446-1452), and it is written as it was.
#[test]
fn a_thing_is_kept_in_a_var() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("things.pta", THINGS)]));
    let decls = declared(&backend, &linked);
    let schema: Vec<(String, String)> = schema_of(&decls, "watch")
        .iter()
        .map(|(n, k)| (n.clone(), kind(k)))
        .collect();
    let kept = &schema.iter().find(|(n, _)| n == "kept").unwrap().1;
    assert!(kept.starts_with("Option(Enum("), "{kept}");
    let entity = |handle: u64, id: u64| {
        Bytes::default()
            .byte(1)
            .uint(0)
            .uint(77)
            .uint(handle)
            .uint(id)
            .int(0)
            .done()
    };
    let block = Bytes::default()
        .byte(1)
        .uint(1)
        .uint(78)
        .uint(5)
        .uint(6)
        .int(-3)
        .int(64)
        .int(9)
        .int(0)
        .done();
    let run_once = |start: Vec<u8>, found: Option<u64>| -> Vec<u8> {
        let mut h = Scripted::new();
        h.server = true;
        h.parts.insert((4, part("watch")), start);
        h.on("manifold:entity/entity#resolve-id", move |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, u8::from(found.is_some()));
            cx.u64(rp + 16, found.unwrap_or(0));
            Ok(vec![])
        });
        h.on("manifold:world/world-time#tick", |_, _| {
            Ok(vec![patina_interp::Val::I64(100)])
        });
        let mut run = Run::new(&linked, h);
        run.dispatch("Watch", "use", (4, 40), (5, 50)).unwrap();
        run.host().parts[&(4, part("watch"))].clone()
    };
    // The entity found again by its lasting id: the same thing, under its new
    // handle.
    let mut found = entity(111, 1001);
    found.pop();
    found.extend(Bytes::default().int(1).done());
    assert_eq!(run_once(entity(11, 1001), Some(111)), found);
    // Its entity gone: `none`, written as none.
    let gone = Bytes::default().byte(0).int(2).done();
    assert_eq!(run_once(entity(11, 1001), None), gone);
    // A block's cell: the same cell.
    let mut cell = block.clone();
    cell.pop();
    cell.extend(Bytes::default().int(1).done());
    assert_eq!(run_once(block, None), cell);
}
