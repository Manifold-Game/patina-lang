//! Rung 13's backend, run against a scripted host: a kind's entries read by
//! `data.all` from `data-kinds.entries` and decoded from their canonical bytes, a
//! record's id in a run made full (`<entry key>/<id>`) and a `ref` written short
//! completed the same way, calls through a trait on a data value (another mod's
//! struct through the host), and a map keyed by strings travelling as its rows.
//! Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const TYPES: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    quests: [Quest]
}

pub struct Quest {
    id: string
    requires: [ref Quest] = []
    tasks: [TaskEntry]
}

pub struct TaskEntry {
    id: string
    kind: QuestTask
}

pub trait QuestTask {
    fn goal() -> int => 1
}

pub struct Collect: QuestTask {
    count: int = 1
    fn goal() -> int => count
}

pub struct Visit: QuestTask {
    place: string
}
";

const READER: &str = "component Reader {
    var found = 0
    var goals = 0

    on use(other) {
        for c in data.all(Chapter) {
            for q in c.quests {
                if q.id == \"game:harvest/first\" { found += 1 }
                if q.id == \"game:harvest/second\" { found += 10 }
                if q.id == \"game:winter/thaw\" { found += 100 }
                for r in q.requires {
                    if r == \"game:harvest/first\" { found += 1000 }
                    if r == \"game:harvest/second\" { found += 10000 }
                }
                for t in q.tasks { goals += t.kind.goal() }
            }
        }
    }
}
";

/// A task's canonical bytes: its id, then its kind's struct name and fields.
fn task(b: Bytes, id: &str, kind: &str, fields: impl FnOnce(Bytes) -> Bytes) -> Bytes {
    fields(b.text(id).text(kind))
}

/// The two chapters, in key order, as `data-kinds.entries` gives them: a root's
/// `id` is its key, not in its bytes.
fn chapters() -> Vec<(&'static str, Vec<u8>)> {
    let harvest = Bytes::default().uint(2);
    // `first`: no requires, one task of 16.
    let harvest = harvest.text("first").uint(0).uint(1);
    let harvest = task(harvest, "seeds", "Collect", |b| b.int(16));
    // `second`: requires `first`, written short; a task of 3 and a visit (goal 1).
    let harvest = harvest.text("second").uint(1).text("first").uint(2);
    let harvest = task(harvest, "t", "Collect", |b| b.int(3));
    let harvest = task(harvest, "v", "Visit", |b| b.text("mill"));
    // `thaw` requires harvest's `second`, written in full.
    let winter = Bytes::default()
        .uint(1)
        .text("thaw")
        .uint(1)
        .text("game:harvest/second")
        .uint(0);
    vec![
        ("game:harvest", harvest.done()),
        ("game:winter", winter.done()),
    ]
}

/// `data-kinds.entries`: `result<list<data-entry>, data-error>` at the return area,
/// each entry its key and its bytes.
fn entries(h: &mut Scripted, kinds: std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    entries_of(h, kinds, chapters);
}

/// [`entries`], the entries `all` gives.
fn entries_of(
    h: &mut Scripted,
    kinds: std::rc::Rc<std::cell::RefCell<Vec<String>>>,
    all: fn() -> Vec<(&'static str, Vec<u8>)>,
) {
    h.on("manifold:storage/data-kinds#entries", move |cx, args| {
        kinds.borrow_mut().push(cx.text(args[0], args[1]));
        let rp = args[2].i32() as u32;
        let mut table = Vec::new();
        let all = all();
        for (key, bytes) in &all {
            let k = cx.alloc(key.as_bytes());
            let b = cx.alloc(bytes);
            for v in [k, key.len() as u32, b, bytes.len() as u32] {
                table.extend_from_slice(&v.to_le_bytes());
            }
        }
        let at = cx.alloc(&table);
        cx.u8(rp, 0);
        cx.u32(rp + 4, at);
        cx.u32(rp + 8, all.len() as u32);
        Ok(vec![])
    });
    // The kind's revision, which a mod reading one kind asks before it reads its
    // entries anew (criterion 4's C06).
    h.on("manifold:storage/data-kinds#revision", |_, _| {
        Ok(vec![patina_interp::Val::I64(1)])
    });
}

#[test]
fn a_run_reads_the_chapters_with_full_ids() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[("quests.pta", TYPES), ("reader.pta", READER)],
    ));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("reader")), default_of(&decls, "reader"));
    let kinds = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    entries(&mut h, std::rc::Rc::clone(&kinds));
    let mut run = Run::new(&linked, h);
    run.dispatch("Reader", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(kinds.borrow().as_slice(), ["game:chapter"]);
    // Every quest's id full; `second`'s ref completed, `thaw`'s as it was; the
    // goals through the trait: 16, 3 and a visit's 1.
    let want = Bytes::default().int(11111).int(20).done();
    assert_eq!(run.host().parts[&(4, part("reader"))], want);
}

/// One chapter, one quest, two tasks: a `Collect` of 4, and another mod's struct
/// (`elsewhere::Far`), keyed by its namespace with its fields after their length, as
/// the engine writes a struct not of the kind's schema (base-lib-4 E19).
fn far_chapter() -> Vec<(&'static str, Vec<u8>)> {
    let b = Bytes::default().uint(1).text("only").uint(0).uint(2);
    let b = task(b, "c", "Collect", |b| b.int(4));
    let b = b
        .text("far")
        .text("elsewhere::Far")
        .uint(3)
        .byte(7)
        .byte(8)
        .byte(9);
    vec![("game:far", b.done())]
}

/// A call through another mod's struct (Q2, K5; trait-remainders): the decode steps
/// past its fields by their length, and the call goes to `calls.call-struct` with its
/// key, the trait method's id and its fields' bytes; the answer is the call's.
#[test]
fn a_call_through_another_mods_struct_goes_to_the_host() {
    let Some(backend) = backend() else { return };
    if backend.bundle.description.features.get("data_delimited") != Some(&true) {
        return;
    }
    let linked = linked(build(
        &backend,
        &[("quests.pta", TYPES), ("reader.pta", READER)],
    ));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("reader")), default_of(&decls, "reader"));
    let kinds = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    entries_of(&mut h, std::rc::Rc::clone(&kinds), far_chapter);
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = std::rc::Rc::clone(&asked);
    h.on("manifold:interop/calls#call-struct", move |cx, args| {
        let name = cx.text(args[0], args[1]);
        let method = args[2].i64() as u64;
        let bytes = cx.bytes(args[3], args[4]);
        seen.borrow_mut().push((name, method, bytes));
        let answer = Bytes::default().int(50).done();
        cx.list_at(args[5].i32() as u32, 0, 4, &answer);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Reader", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        asked.borrow().as_slice(),
        [(
            "elsewhere::Far".to_string(),
            patina_manifold::decls::type_id("game::QuestTask::goal"),
            vec![7, 8, 9]
        )]
    );
    // The goals: the `Collect`'s 4 and the host's 50.
    let want = Bytes::default().int(0).int(54).done();
    assert_eq!(run.host().parts[&(4, part("reader"))], want);
}

const COUNTS: &str = "component Counts {
    var counts: [string: int] = [:]
    var seen = 0

    on use(other) {
        let key: string = \"a/b\"
        counts[key] = (counts[key] ?? 0) + 1
        counts[\"c\"] = 5
        seen = counts.count * 100 + (counts[\"a/b\"] ?? 0)
    }
}
";

#[test]
fn a_map_keyed_by_strings_travels_as_its_rows() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("counts.pta", COUNTS)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("counts")), default_of(&decls, "counts"));
    let mut run = Run::new(&linked, h);
    run.dispatch("Counts", "use", (4, 40), (5, 50)).unwrap();
    let first = Bytes::default()
        .uint(2)
        .text("a/b")
        .int(1)
        .text("c")
        .int(5)
        .int(201)
        .done();
    assert_eq!(run.host().parts[&(4, part("counts"))], first);
    // Read back: the key found by its bytes, changed in place.
    run.dispatch("Counts", "use", (4, 40), (5, 50)).unwrap();
    let second = Bytes::default()
        .uint(2)
        .text("a/b")
        .int(2)
        .text("c")
        .int(5)
        .int(202)
        .done();
    assert_eq!(run.host().parts[&(4, part("counts"))], second);
}

const SAYS: &str = "component Says {
    var n = 0

    on use(other) {
        n += 1
        print.warn(\"used {n} times\")
    }
}
";

#[test]
fn print_is_a_log_line_at_its_level_and_site() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("says.pta", SAYS)]));
    let decls = declared(&backend, &linked);
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let iface = format!("manifold:core/diagnostics@{}", backend.resolved.version);
    let levels = t.param_of(&iface, "log", "level").unwrap();
    let warn = t.case(&levels, "warn").unwrap() as i32;
    let at = t.param_of(&iface, "log", "at").unwrap();
    let mapped = t.case(&at, "mapped").unwrap() as i32;
    let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("says")), default_of(&decls, "says"));
    let seen = std::rc::Rc::clone(&lines);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        seen.borrow_mut()
            .push((args[0].i32(), cx.text(args[1], args[2]), args[3].i32()));
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Says", "use", (4, 40), (5, 50)).unwrap();
    run.dispatch("Says", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        lines.borrow().as_slice(),
        [
            (warn, "used 1 times".to_string(), mapped),
            (warn, "used 2 times".to_string(), mapped)
        ]
    );
}

const CAPPED: &str = "component Capped {
    let cap: int? = 3
    let floor: int? = none
    var n = 0

    on use(other) {
        if let c = cap { n += c }
        if let f = floor { n += 100 }
    }
}
";

/// An optional number setting is its tag and its value in the frame and in the part
/// (a defect found by the stage 7 bytes rows: it was kept as a bare number).
#[test]
fn an_optional_number_setting_is_read_as_written() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("capped.pta", CAPPED)]));
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, false);
    let mut run = Run::new(&linked, h);
    run.dispatch("Capped", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("capped"))],
        Bytes::default().int(3).done()
    );
}
