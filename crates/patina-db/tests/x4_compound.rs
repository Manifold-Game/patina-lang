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
    let out = called.borrow().clone();
    out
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
