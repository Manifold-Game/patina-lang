//! X4 batch: compound values across mods. A provider mod and a dependent built
//! against its `pub` surface, what the checker accepts, and the bytes a call
//! between them carries, run in the interpreter against a scripted host (the
//! caller's side) and the provider's offered entry run on bytes (the callee's).
//! Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::{Backend, Linked};
use review_backend_support::*;

/// The provider's mod id.
const DEP: &str = "belts";

/// Build the provider from `text` and give it and its surface.
fn provider(backend: &Arc<Backend>, text: &str) -> (Build, patina_sema::Interface) {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/belts.pta", text.to_string());
    let b = db.build(DEP, &Default::default());
    assert!(
        errors(&b).is_empty(),
        "the provider builds: {:#?}",
        errors(&b)
    );
    (b, db.interface(DEP))
}

/// Build the dependent from `text` against `surfaces`.
fn dependent(backend: &Arc<Backend>, text: &str, surfaces: Vec<patina_sema::Interface>) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.build(MOD, &Default::default())
}

fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// The caller's side: `component` of `caller` (on entity 2) used by entity 4, which
/// carries the provider's `callee` component; each call between mods it makes, as
/// the function's id and the bytes it sends. Every call is answered with `answer`'s
/// bytes for its function (none: nothing).
fn calls_made(
    backend: &Arc<Backend>,
    caller: &Linked,
    component: &str,
    callee: &str,
    answer: impl Fn(u64) -> Vec<u8> + 'static,
) -> Vec<(u64, Vec<u8>)> {
    use patina_wasm::abi::Types;
    let decls = declared(backend, caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    let local = patina_manifold::decls::snake(component);
    h.parts
        .insert((2, part(&local)), default_of(&decls, &local));
    h.parts.insert(
        (4, patina_manifold::xcalls::component_type(DEP, callee)),
        Vec::new(),
    );
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        let function = args[3].i64() as u64;
        c.borrow_mut().push((function, cx.bytes(args[4], args[5])));
        let reply = answer(function);
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&reply);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, reply.len() as u32);
        Ok(vec![])
    });
    let mut run = Run::new(caller, h);
    run.dispatch(component, "use", (2, 20), (4, 40)).unwrap();
    called.borrow().clone()
}

/// The callee's side: `function` of the provider's `component` offered to another
/// mod's call, run on `bytes` on entity 4; the component's part's bytes after it,
/// and the bytes it answers with.
fn offered(
    backend: &Arc<Backend>,
    callee: &Linked,
    component: &str,
    function: &str,
    bytes: &[u8],
) -> (Vec<u8>, Vec<u8>) {
    let decls = declared(backend, callee);
    let local = patina_manifold::decls::snake(component);
    let type_id = patina_manifold::decls::type_id(&format!("{DEP}:{local}"));
    let mut h = Scripted::new();
    h.parts.insert((4, type_id), default_of(&decls, &local));
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 4);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    let mut run = Run::new(callee, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, bytes).unwrap();
    let out = run
        .call(
            &format!("patina.offer.{component}.{function}"),
            &[
                Val::I32(1),
                Val::I64(4),
                Val::I32(AT as i32),
                Val::I32(bytes.len() as i32),
            ],
        )
        .unwrap();
    let reply = run
        .m
        .mem
        .read(out[0].i32() as u32, (out[1].i32() & i32::MAX) as u32)
        .unwrap()
        .to_vec();
    let part = run.host().parts[&(4, type_id)].clone();
    (part, reply)
}

// ---- (c) a `text` inside a struct, an optional or a list (P0443) ------------------

/// A crier: tells what it is handed in a struct, an optional and a list, and gives
/// texts back in each.
const CRIER: &str = "pub struct Notice {
    title: text
    count: int
}

pub component Crier {
    var heard = 0
    var counted = 0

    pub fn say(m: text) {
        heard += 1
    }

    pub fn post(n: Notice) {
        counted = n.count
    }

    pub fn maybe(m: text?) {
        if let t = m {
            heard += 10
        }
    }

    pub fn cry_all(ms: [text], after: int) {
        heard += ms.count
        counted = after
    }

    pub fn notice() -> Notice {
        return Notice(title: \"Hear ye!\", count: 3)
    }

    pub fn titles() -> [text] {
        return [\"Hear ye!\", \"Hear ye!\"]
    }

    pub fn first() -> text? {
        return \"Hear ye!\"
    }
}
";

const HERALD: &str = "component Herald {
    var got = 0

    on use(by: Entity) {
        if let c: Entity with Crier = by {
            c.Crier.say(\"Hear ye!\")
            c.Crier.post(Notice(title: \"Hear ye!\", count: 2))
            c.Crier.maybe(\"Hear ye!\")
            c.Crier.maybe(none)
            c.Crier.cry_all([\"Hear ye!\", \"Hear ye!\"], after: 5)
            let n = c.Crier.notice()
            got += n.count
            got += c.Crier.titles().count
            if let t = c.Crier.first() {
                got += 100
            }
        }
    }
}
";

/// A text crosses inside a struct, an optional and a list, both ways: the checker
/// takes them, as it took a text alone.
#[test]
fn c_a_text_crosses_in_a_struct_an_optional_and_a_list() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, CRIER);
    let b = dependent(&backend, HERALD, vec![s]);
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

/// The bytes: a text inside is the message's bytes a text alone is, a struct's
/// fields in order, an optional's byte, a list's count.
#[test]
fn c_a_text_inside_is_the_bytes_a_text_alone_is() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, CRIER);
    let caller = linked(dependent(&backend, HERALD, vec![s]));
    let id = |f: &str| patina_manifold::xcalls::function_id(&format!("{DEP}::Crier.{f}"));
    let message = Rc::new(RefCell::new(Vec::new()));
    let m = Rc::clone(&message);
    let (notice, titles, first) = (id("notice"), id("titles"), id("first"));
    let calls = calls_made(&backend, &caller, "Herald", "Crier", move |f| {
        // Answer with the message the caller sent alone (its `say`, first).
        let text = m.borrow().clone();
        let mut out = Vec::new();
        if f == notice {
            out.extend(&text);
            out.push(6); // 3, zigzag
        } else if f == titles {
            out.push(2);
            out.extend(&text);
            out.extend(&text);
        } else if f == first {
            out.push(1);
            out.extend(&text);
        }
        out
    });
    let _ = &message;
    assert_eq!(calls.len(), 8, "{calls:?}");
    let text = calls[0].1.clone();
    assert_eq!(calls[0].0, id("say"));
    assert!(text.len() > 1, "a message's bytes: {text:?}");
    let cat = |parts: &[&[u8]]| parts.concat();
    assert_eq!(calls[1], (id("post"), cat(&[&text, &[4]])));
    assert_eq!(calls[2], (id("maybe"), cat(&[&[1], &text])));
    assert_eq!(calls[3], (id("maybe"), vec![0]));
    assert_eq!(calls[4], (id("cry_all"), cat(&[&[2], &text, &text, &[10]])));
}

/// The callee reads a text inside as it reads one alone, and what follows it where
/// it is.
#[test]
fn c_the_callee_reads_a_text_inside() {
    let Some(backend) = backend() else { return };
    let (b, _) = provider(&backend, CRIER);
    let callee = linked(b);
    let text = Bytes::default().text("hi").done();
    // `post(Notice(title: …, count: 7))`: `counted` is 7.
    let (part, _) = offered(
        &backend,
        &callee,
        "Crier",
        "post",
        &[&text[..], &[14]].concat(),
    );
    assert_eq!(
        part,
        Bytes::default().int(0).int(7).done(),
        "heard 0, counted 7"
    );
    // `cry_all([…, …], after: 9)`: heard 2, counted 9.
    let bytes = [&[2][..], &text, &text, &[18]].concat();
    let (part, _) = offered(&backend, &callee, "Crier", "cry_all", &bytes);
    assert_eq!(part, Bytes::default().int(2).int(9).done());
    // `maybe(…)` and `maybe(none)`.
    let (part, _) = offered(
        &backend,
        &callee,
        "Crier",
        "maybe",
        &[&[1][..], &text].concat(),
    );
    assert_eq!(part, Bytes::default().int(10).int(0).done());
    let (part, _) = offered(&backend, &callee, "Crier", "maybe", &[0]);
    assert_eq!(part, Bytes::default().int(0).int(0).done());
    // What it gives back: a struct's text then its count; a list's count then each.
    let (_, reply) = offered(&backend, &callee, "Crier", "notice", &[]);
    assert_eq!(
        reply.last(),
        Some(&6),
        "the count follows the title: {reply:?}"
    );
    let (_, list) = offered(&backend, &callee, "Crier", "titles", &[]);
    assert_eq!(list[0], 2);
    assert_eq!(
        &list[1..],
        &[&reply[..reply.len() - 1], &reply[..reply.len() - 1]].concat()[..]
    );
    let (_, first) = offered(&backend, &callee, "Crier", "first", &[]);
    assert_eq!(first, [&[1][..], &reply[..reply.len() - 1]].concat());
}

/// A `pub` trait's functions take and give a text, alone or inside a struct, an
/// optional or an enum's case (P0443 refused them before), and a dependent calls
/// them through the thing; the offering component's entry reads them.
#[test]
fn c_a_pub_traits_function_takes_and_gives_a_text() {
    let Some(backend) = backend() else { return };
    let (b, s) = provider(
        &backend,
        "pub struct Notice {
    title: text
    count: int
}

pub enum Cry {
    plain
    worded(words: text)
}

pub trait Announcer {
    fn announce(n: Notice, extra: text?) acts
    fn cry(c: Cry) acts
    fn motto() -> text
}

pub component Board: Announcer {
    var counted = 0

    fn announce(n: Notice, extra: text?) acts {
        counted = n.count
    }

    fn cry(c: Cry) acts {
        counted += 1
    }

    fn motto() -> text {
        return \"Hear ye!\"
    }
}
",
    );
    let d = dependent(
        &backend,
        "component Herald {
    var got = 0

    on use(by: Player) {
        if let a = entity.Announcer? {
            a.announce(Notice(title: \"Hear ye!\", count: 2), extra: none)
            a.cry(.worded(words: \"Oyez!\"))
            by.tell(a.motto())
            got += 1
        }
    }
}
",
        vec![s],
    );
    assert!(errors(&d).is_empty(), "{:#?}", errors(&d));
    assert!(d.linked.is_some(), "it links");
    let callee = linked(b);
    let text = Bytes::default().text("hi").done();
    // `announce(Notice(title: …, count: 7), extra: none)`: counted 7.
    let bytes = [&text[..], &[14, 0]].concat();
    let (part, _) = offered(&backend, &callee, "Board", "announce", &bytes);
    assert_eq!(part, Bytes::default().int(7).done());
    // `announce(…, extra: …)`, the optional's text read past.
    let bytes = [&text[..], &[2, 1], &text].concat();
    let (part, _) = offered(&backend, &callee, "Board", "announce", &bytes);
    assert_eq!(part, Bytes::default().int(1).done());
    // `cry(.worded(words: …))`: its case, then its text.
    let (part, _) = offered(
        &backend,
        &callee,
        "Board",
        "cry",
        &[&[1][..], &text].concat(),
    );
    assert_eq!(part, Bytes::default().int(1).done());
    // `motto()`: a message's bytes, a length then that many.
    let (_, reply) = offered(&backend, &callee, "Board", "motto", &[]);
    assert_eq!(reply[0] as usize, reply.len() - 1, "{reply:?}");
}

// ---- (a) a list or a map inside an optional or an enum's case ----------------------

/// A shelf: takes and gives lists and maps inside an optional and an enum's case. A
/// case's own value can't be a list, and a struct holding one comes from data (P0433):
/// the case holds a data record's struct, which the code hands on.
const SHELF: &str = "pub struct Bag {
    items: [int]
    tag: int
}

pub enum Pick {
    nothing
    some_of(bag: Bag)
}

pub component Shelf {
    var total = 0

    pub fn take(of: [int]?, after: int) {
        if let all = of {
            total = all.count * 10 + after
        } else {
            total = after
        }
    }

    pub fn tally(of: [string: int]?) {
        if let all = of {
            total = all.count + 1000
        }
    }

    pub fn pick(p: Pick) {
        match p {
            .nothing => { total = 0 }
            .some_of(bag) => { total = bag.items.count * 10 + bag.tag }
        }
    }

    pub fn pack(b: Bag?) {
        if let got = b {
            total = got.items.count + got.tag
        }
    }

    pub fn here(of: [Player]?) {
        if let all = of {
            total = all.count
        }
    }

    pub fn stock() -> [int]? {
        return [1, 2, 3]
    }

    pub fn choice() -> Pick {
        return .nothing
    }
}
";

const CLERK: &str = "component Clerk {
    var got = 0

    on use(by: Entity) {
        if let s: Entity with Shelf = by {
            s.Shelf.take([7, 8], after: 1)
            s.Shelf.take(none, after: 2)
            var counts: [string: int] = [:]
            counts[\"a\"] = 4
            s.Shelf.tally(counts)
            if let st = s.Shelf.stock() {
                got += st.count
            }
            let c = s.Shelf.choice()
            match c {
                .some_of(bag) => {
                    got += bag.items.count * 100 + bag.tag * 1000
                    s.Shelf.pack(bag)
                }
                else => { got += 1 }
            }
            s.Shelf.pick(c)
            s.Shelf.pick(.nothing)
            s.Shelf.here(none)
        }
    }
}
";

/// A list or a map in an optional or an enum's case crosses a call to a `pub fn`,
/// both ways (before, P0215: "can't cross between mods").
#[test]
fn a_a_list_or_map_crosses_in_an_optional_or_an_enums_case() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, SHELF);
    let b = dependent(&backend, CLERK, vec![s]);
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

/// The caller's bytes: an optional's byte then the list (its count, its items), an
/// enum's case then only that case's values; and what it reads back.
#[test]
fn a_the_caller_writes_and_reads_rows_inside() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, SHELF);
    let caller = linked(dependent(&backend, CLERK, vec![s]));
    let id = |f: &str| patina_manifold::xcalls::function_id(&format!("{DEP}::Shelf.{f}"));
    let (stock, choice) = (id("stock"), id("choice"));
    let decls = declared(&backend, &caller);
    let calls = calls_made(&backend, &caller, "Clerk", "Shelf", move |f| {
        if f == stock {
            // Two items: 1, 2.
            vec![1, 2, 2, 4]
        } else if f == choice {
            // `.some_of(items: [5, 5, 5], tag: 2)`.
            vec![1, 3, 10, 10, 10, 4]
        } else {
            vec![]
        }
    });
    assert_eq!(
        calls,
        [
            (id("take"), vec![1, 2, 14, 16, 2]),
            (id("take"), vec![0, 4]),
            (
                id("tally"),
                [&[1, 1][..], &Bytes::default().text("a").int(4).done()].concat()
            ),
            (stock, vec![]),
            (choice, vec![]),
            // The bag the answer held, handed on: in an optional, then in its case.
            (id("pack"), vec![1, 3, 10, 10, 10, 4]),
            (id("pick"), vec![1, 3, 10, 10, 10, 4]),
            (id("pick"), vec![0]),
            (id("here"), vec![0]),
        ]
    );
    let _ = decls;
}

/// What the caller made of the answers: `got` is 2 (the stock's count) + 300 + 2000.
#[test]
fn a_the_caller_reads_rows_inside_an_answer() {
    let Some(backend) = backend() else { return };
    use patina_wasm::abi::Types;
    let (_, s) = provider(&backend, SHELF);
    let caller = linked(dependent(&backend, CLERK, vec![s]));
    let id = |f: &str| patina_manifold::xcalls::function_id(&format!("{DEP}::Shelf.{f}"));
    let (stock, choice) = (id("stock"), id("choice"));
    let decls = declared(&backend, &caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("clerk")), default_of(&decls, "clerk"));
    h.parts.insert(
        (4, patina_manifold::xcalls::component_type(DEP, "Shelf")),
        Vec::new(),
    );
    h.on("manifold:interop/calls#call", move |cx, args| {
        let f = args[3].i64() as u64;
        let reply: Vec<u8> = if f == stock {
            vec![1, 2, 2, 4]
        } else if f == choice {
            vec![1, 3, 10, 10, 10, 4]
        } else {
            vec![]
        };
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&reply);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, reply.len() as u32);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Clerk", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        run.host().parts[&(2, part("clerk"))],
        Bytes::default().int(2 + 300 + 2000).done()
    );
}

/// The callee's entry reads rows inside an optional and an enum's case, and writes
/// them in its answer.
#[test]
fn a_the_callee_reads_and_writes_rows_inside() {
    let Some(backend) = backend() else { return };
    let (b, _) = provider(&backend, SHELF);
    let callee = linked(b);
    let total = |n: i64| Bytes::default().int(n).done();
    let (part, _) = offered(&backend, &callee, "Shelf", "take", &[1, 2, 14, 16, 2]);
    assert_eq!(part, total(21));
    let (part, _) = offered(&backend, &callee, "Shelf", "take", &[0, 4]);
    assert_eq!(part, total(2));
    let (part, _) = offered(&backend, &callee, "Shelf", "pick", &[1, 3, 0, 0, 0, 6]);
    assert_eq!(part, total(33));
    let (part, _) = offered(&backend, &callee, "Shelf", "pick", &[0]);
    assert_eq!(part, total(0));
    let counts = [
        &[1, 2][..],
        &Bytes::default().text("a").int(1).text("b").int(2).done(),
    ]
    .concat();
    let (part, _) = offered(&backend, &callee, "Shelf", "tally", &counts);
    assert_eq!(part, total(1002));
    let (part, _) = offered(&backend, &callee, "Shelf", "tally", &[0]);
    assert_eq!(part, total(0));
    let (part, _) = offered(&backend, &callee, "Shelf", "pack", &[1, 2, 2, 4, 10]);
    assert_eq!(part, total(7));
    let (part, _) = offered(&backend, &callee, "Shelf", "pack", &[0]);
    assert_eq!(part, total(0));
    // An optional list of players: each a player's five varints.
    let (part, _) = offered(
        &backend,
        &callee,
        "Shelf",
        "here",
        &[1, 2, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10],
    );
    assert_eq!(part, total(2));
    let (_, reply) = offered(&backend, &callee, "Shelf", "stock", &[]);
    assert_eq!(reply, [1, 3, 2, 4, 6]);
    let (_, reply) = offered(&backend, &callee, "Shelf", "choice", &[]);
    assert_eq!(reply, [0]);
}

// ---- (d) a dependency's `extend` of a type other than an entity's (P0215) ---------

/// A dependency's `extend` of its struct and of a host value: free functions of the
/// dependency, the receiver the call's first value.
const SPANS: &str = "pub struct Span {
    low: int
    high: int
}

extend Span {
    pub fn width(by: int) -> int {
        return (self.high - self.low) * by
    }

    pub fn widened(by: int) -> Span {
        return Span(low: self.low - by, high: self.high + by)
    }
}
";

const MEASURE: &str = "component Measure {
    var got = 0

    on use(by: Entity) {
        let s = Span(low: 2, high: 7)
        got = s.width(by: 3)
        let w = s.widened(by: 1)
        got += w.high
    }
}
";

/// A dependency's `extend` of its own struct is called from another mod as one of
/// an entity's type is (before, P0215: "it extends a value that isn't an
/// entity's").
#[test]
fn d_a_dependencys_extend_of_a_struct_is_called() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, SPANS);
    assert!(
        s.text.contains(
            "extend Span {
    pub fn width(by: int) -> int"
        ),
        "{}",
        s.text
    );
    let b = dependent(&backend, MEASURE, vec![s]);
    assert!(errors(&b).is_empty(), "{:#?}", errors(&b));
    assert!(b.linked.is_some(), "it links");
}

/// The caller's bytes: a free call, the struct's fields first, then its arguments;
/// and it reads the answer.
#[test]
fn d_the_caller_sends_the_receiver_first() {
    let Some(backend) = backend() else { return };
    use patina_wasm::abi::Types;
    let (_, s) = provider(&backend, SPANS);
    let caller = linked(dependent(&backend, MEASURE, vec![s]));
    let decls = declared(&backend, &caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let target = t.param_of(&calls, "call", "target").unwrap();
    let free = t.case(&target, "free").unwrap();
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let width = patina_manifold::xcalls::function_id(&format!("{DEP}::Span.width"));
    let widened = patina_manifold::xcalls::function_id(&format!("{DEP}::Span.widened"));
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("measure")), default_of(&decls, "measure"));
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        let f = args[3].i64() as u64;
        c.borrow_mut()
            .push((args[0].i32() as u32, f, cx.bytes(args[4], args[5])));
        // `width`: 15; `widened`: `Span(low: 1, high: 8)`.
        let reply: Vec<u8> = if f == width { vec![30] } else { vec![2, 16] };
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&reply);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, reply.len() as u32);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Measure", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        called.borrow().as_slice(),
        [
            (free, width, vec![4, 14, 6]),
            (free, widened, vec![4, 14, 2])
        ],
        "free calls, the receiver first"
    );
    assert_eq!(
        run.host().parts[&(2, part("measure"))],
        Bytes::default().int(15 + 8).done()
    );
}

/// The dependency's entry for the call: it reads the receiver, then the
/// arguments, and answers.
#[test]
fn d_the_dependency_offers_its_extend_as_a_free_function() {
    let Some(backend) = backend() else { return };
    let (b, _) = provider(&backend, SPANS);
    let callee = linked(b);
    let mut run = Run::new(&callee, Scripted::new());
    let mut answer = |function: &str, bytes: &[u8]| {
        const AT: u32 = 3 << 20;
        run.m.mem.ensure(AT + bytes.len() as u32 + 8);
        run.m.mem.write(AT, bytes).unwrap();
        let out = run
            .call(
                &format!("patina.offer.{function}"),
                &[
                    Val::I32(1),
                    Val::I64(0),
                    Val::I32(AT as i32),
                    Val::I32(bytes.len() as i32),
                ],
            )
            .unwrap();
        run.m
            .mem
            .read(out[0].i32() as u32, out[1].i32() as u32)
            .unwrap()
            .to_vec()
    };
    // `Span(low: 2, high: 7).width(by: 3)` is 15.
    assert_eq!(answer("Span.width", &[4, 14, 6]), [30]);
    // `.widened(by: 1)` is `Span(low: 1, high: 8)`.
    assert_eq!(answer("Span.widened", &[4, 14, 2]), [2, 16]);
}

/// A player's `extend` isn't called from another mod yet: it would run on its body's
/// parts, which the call doesn't lend (P0215).
#[test]
fn d_a_players_extend_is_still_refused() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(
        &backend,
        "extend Player {
    pub fn cheer() -> int {
        return 1
    }
}
",
    );
    let b = dependent(
        &backend,
        "component Fan {
    var n = 0

    on use(by: Player) {
        n = by.cheer()
    }
}
",
        vec![s],
    );
    let e = errors(&b);
    assert!(
        e.iter()
            .any(|(c, m)| *c == "P0215" && m.contains("extends a value that can't cross")),
        "{e:#?}"
    );
}

// ---- (b) lists, maps, things and trait values in trait calls and events -----------
// [X4 (b), the owner's decision, 2026-12-04; a trait's event carries its values,
// 2026-12-04]

/// A store: a `pub` trait whose functions take and give a list, a map, a thing and a
/// struct's trait value, and whose event carries a list, a map and a thing; a
/// component offering it raises the event with its values.
const STORE: &str = "pub trait Lit {
    fn brightness() -> int
}

pub trait Tint {
    fn shade() -> int
}

pub struct Red: Tint {
    depth: int

    fn shade() -> int => depth
}

pub trait Store {
    fn stock(items: [int], prices: [int: int], light: Lit?, tint: Tint) acts
    fn listed() -> [int]
    fn priced() -> [int: int]
    fn lights(near: [Lit]) -> int
    event restocked(items: [int], prices: [int: int], light: Lit?)
}

pub component Shop: Store {
    var counted = 0

    fn stock(items: [int], prices: [int: int], light: Lit?, tint: Tint) acts {
        var sum = 0
        for i in items {
            sum += i
        }
        counted = sum * 100 + prices.count * 10 + tint.shade()
        emit restocked(items, prices: prices, light: light)
    }

    fn listed() -> [int] {
        return [1, 2, 3]
    }

    fn priced() -> [int: int] {
        return [4: 40]
    }

    fn lights(near: [Lit]) -> int {
        return near.count
    }
}
";

/// A game that calls the store through the trait, handing it a list, a map, a thing
/// and its own struct, and hears the store's event from whatever offers it.
const SHOPPER: &str = "pub struct Blue: Tint {
    depth: int

    fn shade() -> int => depth * 2
}

component Shopper {
    var got = 0

    on use(by: Entity) {
        if let s = entity.Store? {
            s.stock([1, 2], prices: [1: 10, 2: 20], light: entity.Lit?, tint: Blue(depth: 3))
            got = s.listed().count + s.priced().count
            got += s.lights(world.all(Lit, within: 5m, of: entity.position))
        }
    }
}

component Ledger {
    var heard = 0
    var total = 0
    var lit = 0

    on Store.restocked(thing: Store, items: [int], prices: [int: int], light: Lit?) {
        heard += 1
        for i in items {
            total += i
        }
        total += prices.count * 1000
        if let l = light {
            lit = 1
        }
    }
}
";

/// A `pub` trait's functions take and give a list, a map, a thing and a struct's
/// trait value, and its event carries a list, a map and a thing (P0443 and P0511
/// refused them before); a dependent calls them through the thing and hears the
/// event with its values.
#[test]
fn b_a_traits_calls_and_events_carry_lists_maps_things_and_trait_values() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, STORE);
    let d = dependent(&backend, SHOPPER, vec![s]);
    assert!(errors(&d).is_empty(), "{:#?}", errors(&d));
    let linked = d.linked.as_ref().expect("it links");
    assert!(
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name.starts_with("patina.dispatch.Ledger.trait.")
                && f.name.ends_with("::Store.restocked")),
        "the trait's event is heard"
    );
}

/// A raise the host saw: whose key (the trait's, or `own`), the event, its values' bytes.
type Raised = (String, String, Vec<u8>);

/// The offering component's entry reads a list, a map and a struct's trait value,
/// and raises the trait's event with its values' bytes: the component's own event
/// and the trait's, each the same bytes.
#[test]
fn b_the_offerer_reads_them_and_raises_its_event_with_its_values() {
    let Some(backend) = backend() else { return };
    let (b, _) = provider(&backend, STORE);
    let callee = linked(b);
    let decls = declared(&backend, &callee);
    let type_id = patina_manifold::decls::type_id(&format!("{DEP}:shop"));
    let raised: Rc<RefCell<Vec<Raised>>> = Rc::default();
    let mut h = Scripted::new();
    h.parts.insert((4, type_id), default_of(&decls, "shop"));
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 4);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    let r = Rc::clone(&raised);
    h.on("manifold:entity/messages#raise-trait", move |cx, args| {
        let key = String::from_utf8(cx.bytes(args[2], args[3])).unwrap();
        let event = String::from_utf8(cx.bytes(args[4], args[5])).unwrap();
        r.borrow_mut()
            .push((key, event, cx.bytes(args[6], args[7])));
        ok(cx, args)
    });
    let r = Rc::clone(&raised);
    h.on("manifold:entity/messages#raise", move |cx, args| {
        let key = String::from_utf8(cx.bytes(args[1], args[2])).unwrap();
        r.borrow_mut()
            .push(("own".into(), key, cx.bytes(args[3], args[4])));
        ok(cx, args)
    });
    let mut run = Run::new(&callee, h);
    // `stock([1, 2], prices: [1: 10], light: none, tint: Red(depth: 7))`.
    let red = [&Bytes::default().text("Red").done()[..], &[1, 14]].concat();
    let bytes = [&[2, 2, 4, 1, 2, 20, 0][..], &red].concat();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    run.call(
        "patina.offer.Shop.stock",
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I32(AT as i32),
            Val::I32(bytes.len() as i32),
        ],
    )
    .unwrap();
    // 3 * 100 + 1 * 10 + 7.
    assert_eq!(
        run.host().parts[&(4, type_id)],
        Bytes::default().int(317).done()
    );
    // The values' bytes: the list, the map, then the thing that isn't there.
    let values = vec![2, 2, 4, 1, 2, 20, 0];
    let raised = raised.borrow().clone();
    assert!(
        raised.contains(&("own".into(), "shop.restocked".into(), values.clone())),
        "{raised:#?}"
    );
    assert!(
        raised.contains(&(format!("{DEP}::Store"), "restocked".into(), values.clone())),
        "{raised:#?}"
    );
}

/// The hearer of a trait's event is handed the thing, then the event's values read
/// from their bytes.
#[test]
fn b_the_hearer_reads_a_trait_events_values() {
    let Some(backend) = backend() else { return };
    let (_, s) = provider(&backend, STORE);
    let d = dependent(&backend, SHOPPER, vec![s]);
    let caller = linked(d);
    let decls = declared(&backend, &caller);
    let dispatch = caller
        .pir
        .functions
        .iter()
        .find(|f| {
            f.name.starts_with("patina.dispatch.Ledger.trait.")
                && f.name.ends_with("::Store.restocked")
        })
        .map(|f| f.name.clone())
        .expect("the trait's event is heard");
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("ledger")), default_of(&decls, "ledger"));
    let mut run = Run::new(&caller, h);
    // `restocked([1, 2], prices: [1: 10, 2: 20], light: none)`.
    let values = [2u8, 2, 4, 2, 2, 20, 4, 40, 0];
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + values.len() as u32 + 8);
    run.m.mem.write(AT, &values).unwrap();
    let offer = patina_manifold::decls::type_id(&format!("{DEP}:shop"));
    run.call(
        &dispatch,
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(offer as i64),
            Val::I64(0),
            Val::I64(i64::from(AT)),
            Val::I64(values.len() as i64),
        ],
    )
    .unwrap();
    // Heard once; 1 + 2 + two prices * 1000; no light.
    assert_eq!(
        run.host().parts[&(4, part("ledger"))],
        Bytes::default().int(1).int(2003).int(0).done()
    );
}

/// A component's own event carries a list, a map and a thing too, heard where it
/// is needed.
#[test]
fn b_a_components_own_event_carries_them() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "scripts/p.pta",
            "trait Lit {
    fn brightness() -> int
}

component Tally {
    var n = 0
    event counted(items: [int], by: [Entity: int], light: Lit?, who: [Player])

    on use(by: Player) {
        n += 1
        emit counted([1, 2], by: [entity: 3], light: none, who: [by])
    }
}

component Board {
    needs tally: Tally
    var seen = 0

    on tally.counted(items: [int], by: [Entity: int], light: Lit?, who: [Player]) {
        seen = items.count + by.count + who.count
    }
}
",
        )],
    );
    let e: Vec<_> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert!(e.is_empty(), "{e:#?}");
    assert!(b.linked.is_some(), "it links");
}

/// What still can't go: a unique value in a trait's call (P0443), a `text` in an
/// event (P0511), and an offerer's own declaration of a trait's event that carries
/// other values than the trait's (P0511).
#[test]
fn b_what_still_cant_cross_is_refused_where_it_is_written() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/belts.pta",
        "pub amount Coins

pub trait Store {
    fn pay(c: Coins) acts
    event said(words: text)
    event changed(level: int)
}

component Shop: Store {
    event changed(level: bool)

    fn pay(c: Coins) acts {
    }
}
"
        .to_string(),
    );
    let b = db.build(DEP, &Default::default());
    let e = errors(&b);
    assert!(
        e.iter()
            .any(|(c, m)| *c == "P0443" && m.contains("`Coins` can't cross")),
        "{e:#?}"
    );
    assert!(
        e.iter()
            .any(|(c, m)| *c == "P0511" && m.contains("can't carry a text")),
        "{e:#?}"
    );
    assert!(
        e.iter()
            .any(|(c, m)| *c == "P0511" && m.contains("`changed` is `Store`'s event")),
        "{e:#?}"
    );
}
