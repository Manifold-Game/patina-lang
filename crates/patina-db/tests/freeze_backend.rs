//! Rung 8 (the freeze spell), the backend: what a mod whose components offer a trait
//! declares to the engine, and what the engine's call of an offered function does,
//! run in the interpreter against a scripted host (`review_backend_support`).
//!
//! A function a `pub` trait promises is reachable by any mod through the host's
//! offer table; a trait that is not `pub` never reaches it.

mod review_backend_support;

use patina_manifold::ManifoldLinked;
use std::sync::Arc;

use patina_db::Db;
use patina_host::Value;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::decls::type_id;
use patina_manifold::{Backend, Linked};
use patina_sema::Interface;
use review_backend_support::*;

const FREEZABLE: &str = "pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => false
    event thawed()
}
";

/// The mod `id` of `files`, against its dependencies' surfaces: a database, kept
/// for its own surface.
fn a_mod(backend: &Arc<Backend>, files: &[(&str, &str)], deps: &[Interface]) -> Db {
    let mut db = Db::new(backend.clone());
    db.set_verify(true);
    db.set_assets(assets());
    for (path, text) in files {
        db.set_file(&format!("scripts/{path}"), text.to_string());
    }
    db.set_interfaces(deps.to_vec());
    db
}

fn link(db: &mut Db, id: &str) -> Linked {
    linked(db.build(id, &Default::default()))
}

fn base(backend: &Arc<Backend>, text: &str) -> Interface {
    a_mod(backend, &[("base.pta", text)], &[]).interface("base")
}

const CRATE: &str = "component Crate: Freezable {
    sync var cold = false
    var chills = 0
    fn freeze(duration: time) acts {
        cold = true
        if duration > 2s { chills += 10 } else { chills += 1 }
    }
    fn is_frozen() -> bool => cold
}
component Shelf: Freezable {
    var n = 0
    fn freeze(duration: time) acts { n += 1 }
}
";

/// Each offer as (component type id, method id, function name).
fn offers(backend: &Backend, linked: &Linked) -> Vec<(u64, u64, String)> {
    let decls = declared(backend, linked);
    let calls = at(&decls, "calls");
    let names: Vec<(u64, String)> = items(at(calls, "functions"))
        .iter()
        .map(|f| (uint(at(f, "id")), text(at(f, "name")).to_string()))
        .collect();
    items(at(calls, "offers"))
        .iter()
        .map(|o| {
            let function = uint(at(o, "function"));
            let name = names
                .iter()
                .find(|(id, _)| *id == function)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| panic!("offer of an undeclared function {function:#x}"));
            (uint(at(o, "component")), uint(at(o, "method")), name)
        })
        .collect()
}

/// `calls.call-each` answered as one `calls.call` a thing would be [lists-seams S6]:
/// each thing's entity and component, the method and the arguments' bytes to `each`,
/// in list order, and every outcome `returned` with no bytes.
fn call_each_as_calls(h: &mut Scripted, mut each: impl FnMut(u64, u64, u64, Vec<u8>) + 'static) {
    h.on("manifold:interop/calls#call-each", move |cx, args| {
        let method = args[0].i64() as u64;
        let things = cx.bytes(args[1], Val::I32(args[2].i32() * 24));
        let bytes = cx.bytes(args[4], args[5]);
        let word = |r: &[u8], k: usize| u64::from_le_bytes(r[8 * k..8 * k + 8].try_into().unwrap());
        for row in things.chunks(24) {
            each(word(row, 0), word(row, 2), method, bytes.clone());
        }
        let rp = args[8].i32() as u32;
        cx.list_at(rp, 0, 4, &vec![0u8; things.len() / 24]);
        for payload in [12, 20, 28] {
            cx.list_at(rp, 0, payload, &[]);
        }
        Ok(vec![])
    });
}

fn method(owner: &str, name: &str) -> u64 {
    type_id(&format!("{owner}::Freezable::{name}"))
}

/// What a mod has to do with each trait other mods can name, as its declarations
/// say it: the trait's key, the id of the shape it was built against, and
/// `Declares`, `Uses` or `Offers <the component's type id>`.
fn traits_declared(backend: &Backend, linked: &Linked) -> Vec<(String, u64, String)> {
    let decls = declared(backend, linked);
    items(at(&decls, "traits"))
        .iter()
        .map(|t| {
            let role = match at(t, "role") {
                Value::Variant(name, Some(payload)) => {
                    format!("{name} {:#x}", uint(at(payload, "component")))
                }
                Value::Variant(name, None) => name.clone(),
                other => panic!("a role: {other:?}"),
            };
            (text(at(t, "key")).to_string(), uint(at(t, "shape")), role)
        })
        .collect()
}

/// The id of this file's trait's shape ([`FREEZABLE`]).
fn freezable_shape() -> u64 {
    type_id("fn freeze(time)->nothing;fn is_frozen()->bool;event thawed;")
}

/// The id of the example's trait's shape (`base__freezable.pta`, base-logic's as it
/// shows it): since base-logic 0.3.0 (the owner's item 683) it promises a required
/// `thaw`, so its shape, and the id an offerer and a caster meet by, is not
/// [`FREEZABLE`]'s.
fn example_shape() -> u64 {
    type_id("fn freeze(time)->nothing;fn thaw()->nothing;fn is_frozen()->bool;event thawed;")
}

/// An offerer declares, for each component and trait: every function the trait
/// promises under the trait function's own id (the default it left out too), each
/// naming a function the mod declares, with what it reads and writes and a
/// signature; and that the component offers the trait, in the shape the mod was
/// built against. Nothing hidden is offered beside them.
#[test]
fn an_offerer_declares_what_it_offers() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let linked = link(
        &mut a_mod(&backend, &[("crate.pta", CRATE)], &[base]),
        "belt",
    );
    let got = offers(&backend, &linked);
    let krate = type_id("belt:crate");
    let shelf = type_id("belt:shelf");
    let of = |component: u64| -> Vec<String> {
        let mut names: Vec<String> = got
            .iter()
            .filter(|(c, _, _)| *c == component)
            .map(|(_, _, n)| n.clone())
            .collect();
        names.sort();
        names
    };
    assert_eq!(of(krate), ["belt::Crate.freeze", "belt::Crate.is_frozen"]);
    assert_eq!(
        of(shelf),
        [
            "belt::Shelf.freeze",
            // The default, compiled into the offerer as its own.
            "belt::Shelf.is_frozen",
        ]
    );
    // A trait function's id is its trait's mod, the trait and the function: the
    // same in every mod, whoever offers.
    let id_of = |component: u64, name: &str| {
        got.iter()
            .find(|(c, _, n)| *c == component && n == name)
            .map(|(_, m, _)| *m)
            .unwrap()
    };
    assert_eq!(id_of(krate, "belt::Crate.freeze"), method("base", "freeze"));
    assert_eq!(id_of(shelf, "belt::Shelf.freeze"), method("base", "freeze"));
    assert_eq!(
        id_of(shelf, "belt::Shelf.is_frozen"),
        method("base", "is_frozen")
    );
    // That each component offers the trait is a declaration of its own: the
    // trait by its mod and name, and the shape this mod was built against.
    assert_eq!(
        traits_declared(&backend, &linked),
        [
            (
                "base::Freezable".to_string(),
                freezable_shape(),
                format!("Offers {krate:#x}")
            ),
            (
                "base::Freezable".to_string(),
                freezable_shape(),
                format!("Offers {shelf:#x}")
            ),
        ]
    );

    // What the functions declare.
    let decls = declared(&backend, &linked);
    let functions = items(at(at(&decls, "calls"), "functions"));
    let freeze = functions
        .iter()
        .find(|f| text(at(f, "name")) == "belt::Crate.freeze")
        .unwrap();
    assert_ne!(uint(at(freeze, "signature")), 0);
    assert_eq!(uint(at(freeze, "id")), type_id("belt::Crate.freeze"));
    let writes: Vec<u64> = items(at(at(freeze, "access"), "write_components"))
        .iter()
        .map(uint)
        .collect();
    assert!(
        writes.contains(&type_id("belt:crate")) && writes.contains(&type_id("belt:crate--public")),
        "{writes:?}"
    );
    assert!(matches!(at(freeze, "predicted"), Value::Bool(false)));
    // The engine runs it with the powers a handler has (it may start a task,
    // raise an event).
    let with_domains: Vec<u64> = items(at(at(&decls, "script"), "function_domains"))
        .iter()
        .map(|d| uint(at(d, "function")))
        .collect();
    assert!(with_domains.contains(&type_id("belt::Crate.freeze")));
}

/// A trait that is not `pub` never reaches the host: nothing is offered, no
/// function is declared for it, and the mod exports nothing for the engine to call.
#[test]
fn a_trait_that_is_not_pub_is_never_offered_to_the_host() {
    let Some(backend) = backend() else { return };
    let private = format!("{}{CRATE}", FREEZABLE.replace("pub trait", "trait"));
    let linked = link(
        &mut a_mod(&backend, &[("crate.pta", &private)], &[]),
        "belt",
    );
    let decls = declared(&backend, &linked);
    assert!(
        matches!(decls.field("calls"), Some(Value::Option(None))),
        "{:?}",
        decls.field("calls")
    );
    assert!(linked.pir.function("patina.export.call").is_none());
    assert!(
        linked
            .pir
            .functions
            .iter()
            .all(|f| !f.name.starts_with("patina.offer.")),
        "no entry for a trait only the mod can name"
    );
    // The same trait, `pub`: its offers are there, under the mod's own name.
    let public = format!("{FREEZABLE}{CRATE}");
    let linked = link(&mut a_mod(&backend, &[("crate.pta", &public)], &[]), "belt");
    let got = offers(&backend, &linked);
    assert!(
        got.iter()
            .any(|(c, m, _)| *c == type_id("belt:crate") && *m == method("belt", "freeze")),
        "{got:?}"
    );
    assert!(linked.pir.function("patina.export.call").is_some());
}

/// A trait's shape is part of what "offers it" means: the structure of every type
/// its functions take and give, all the way down. A case added to an enum, a
/// field added to a struct, a changed type: each is another shape in the offerer's
/// declaration, so a mod built against the old shape is not found by one built
/// against the new. What does not
/// change the bytes does not change it: a parameter's name, a default's code.
#[test]
fn a_traits_shape_is_the_structure_of_what_its_functions_take() {
    let Some(backend) = backend() else { return };
    let contract = "pub enum Mood { calm, cross }
pub enum Order { rest, go(to: Vec3, fast: bool) }
pub struct Tally {
    count: int
    mood: Mood
}
pub trait Probe {
    fn poke(order: Order, tally: Tally) -> int
    fn quiet() -> bool => false
}
";
    let offerer = "component Dummy: Probe {
    var n = 0
    fn poke(order: Order, tally: Tally) -> int { return tally.count }
}
";
    let is_of = |contract: &str, offerer: &str| {
        let base = base(&backend, contract);
        let linked = link(&mut a_mod(&backend, &[("d.pta", offerer)], &[base]), "belt");
        let declared = traits_declared(&backend, &linked);
        let (key, shape, role) = &declared[0];
        assert!(role.starts_with("Offers "), "{declared:?}");
        (*shape, key.clone())
    };
    let (is, any) = is_of(contract, offerer);
    let changed = [
        // A case added to a plain enum a struct holds.
        contract.replace("{ calm, cross }", "{ calm, cross, glad }"),
        // A case added to an enum with values.
        contract.replace(
            "go(to: Vec3, fast: bool) }",
            "go(to: Vec3, fast: bool), stop }",
        ),
        // A value added to a case.
        contract.replace("fast: bool)", "fast: bool, far: distance)"),
        // A field added to a struct.
        contract.replace("    mood: Mood\n", "    mood: Mood\n    far: distance\n"),
        // A field's name: it says which value it is.
        contract.replace("count: int", "total: int"),
        // What a function gives back.
        contract.replace("-> bool => false", "-> int => 0"),
    ];
    for c in &changed {
        let offerer = offerer.replace("tally.count", "1");
        let (other, same_any) = is_of(c, &offerer);
        assert_ne!(other, is, "another shape:\n{c}");
        assert_eq!(same_any, any, "still the same trait by name:\n{c}");
    }
    let unchanged = [
        // A parameter's name is a label at the call, not part of the bytes.
        (
            contract.replace("fn poke(order: Order,", "fn poke(what: Order,"),
            offerer.replace("fn poke(order: Order,", "fn poke(what: Order,"),
        ),
        // A default's code is the offerer's own once built.
        (contract.replace("=> false", "=> true"), offerer.to_string()),
    ];
    for (c, o) in &unchanged {
        assert_eq!(is_of(c, o).0, is, "the same shape:\n{c}");
    }
}

const THING: u64 = 41;
const HANDLE: i32 = 1;
const INPUT: u32 = 5 << 20;

/// A host on which entity [`THING`] carries every part the mod declares, fresh,
/// and has the lasting id 4100.
fn host_with_thing(backend: &Backend, linked: &Linked) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &declared(backend, linked), THING, false);
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, 4100);
        Ok(vec![])
    });
    h
}

/// The host's call of an offered function with `args`: the bytes it answers.
fn offered(run: &mut Run<'_>, entry: &str, args: &[u8]) -> Vec<u8> {
    run.m.mem.ensure(INPUT + args.len() as u32 + 8);
    run.m.mem.write(INPUT, args).unwrap();
    let out = run
        .call(
            &format!("patina.offer.{entry}"),
            &[
                Val::I32(HANDLE),
                Val::I64(THING as i64),
                Val::I32(INPUT as i32),
                Val::I32(args.len() as i32),
            ],
        )
        .unwrap_or_else(|e| panic!("{entry}: {e:?}"));
    let bytes = run
        .m
        .mem
        .read(out[0].i32() as u32, out[1].i32() as u32)
        .unwrap()
        .to_vec();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    bytes
}

/// The host runs an offered function on the entity's own frames: the arguments
/// come from the call's bytes, the vars it changed are written back, and what it
/// gives back is bytes. A default answers for the offerer that left it out.
#[test]
fn the_host_runs_an_offered_function_on_the_entitys_frames() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let linked = link(
        &mut a_mod(&backend, &[("crate.pta", CRATE)], &[base]),
        "belt",
    );
    let mut run = Run::new(&linked, host_with_thing(&backend, &linked));

    assert_eq!(offered(&mut run, "Crate.is_frozen", &[]), [0]);
    // `freeze(5s)`: a time is eight bytes.
    assert_eq!(
        offered(
            &mut run,
            "Crate.freeze",
            &Bytes::default().float(5.0).done()
        ),
        [0u8; 0]
    );
    let public = type_id("belt:crate--public");
    let plain = type_id("belt:crate");
    assert_eq!(
        run.host().written(THING, public).last().unwrap().bytes,
        Bytes::default().byte(1).done(),
        "`cold` is true"
    );
    assert_eq!(
        run.host().written(THING, plain).last().unwrap().bytes,
        Bytes::default().int(10).done(),
        "the long freeze"
    );
    assert_eq!(offered(&mut run, "Crate.is_frozen", &[]), [1]);
    assert_eq!(
        offered(
            &mut run,
            "Crate.freeze",
            &Bytes::default().float(1.0).done()
        ),
        [0u8; 0]
    );
    assert_eq!(
        run.host().written(THING, plain).last().unwrap().bytes,
        Bytes::default().int(11).done()
    );
    // The shelf leaves `is_frozen` to the trait: false, whatever it has done.
    assert_eq!(
        offered(
            &mut run,
            "Shelf.freeze",
            &Bytes::default().float(1.0).done()
        ),
        [0u8; 0]
    );
    assert_eq!(offered(&mut run, "Shelf.is_frozen", &[]), [0]);
}

/// The engine's entry: `plugin-calls#call` with the function's id and the entity
/// as the call's target gives `returned(bytes)`; an id the mod never declared
/// gives `failed`.
#[test]
fn the_engines_call_reaches_an_offered_function_by_its_id() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let linked = link(
        &mut a_mod(&backend, &[("crate.pta", CRATE)], &[base]),
        "belt",
    );
    let mut run = Run::new(&linked, host_with_thing(&backend, &linked));
    let mut call = |function: u64| -> (u8, Vec<u8>) {
        let rp = run
            .call(
                "patina.export.call",
                &[
                    Val::I32(HANDLE),
                    // caller: its module's name and how deep the call is.
                    Val::I32(0),
                    Val::I32(0),
                    Val::I32(1),
                    // target: component(entity, component type).
                    Val::I32(1),
                    Val::I64(THING as i64),
                    Val::I64(type_id("belt:crate") as i64),
                    Val::I64(function as i64),
                    Val::I32(0),
                    Val::I32(0),
                ],
            )
            .unwrap()[0]
            .i32() as u32;
        let tag = run.m.mem.read(rp, 1).unwrap()[0];
        let word = |at: u32, m: &patina_interp::Memory| {
            u32::from_le_bytes(m.read(at, 4).unwrap().try_into().unwrap())
        };
        let (ptr, len) = (word(rp + 4, &run.m.mem), word(rp + 8, &run.m.mem));
        (tag, run.m.mem.read(ptr, len).unwrap().to_vec())
    };
    assert_eq!(call(type_id("belt::Crate.is_frozen")), (0, vec![0]));
    assert_eq!(call(type_id("belt::nothing")).0, 1, "failed");
}

/// Everything that crosses between mods, there and back: whole numbers, bools,
/// text, a place, an enum, an enum with values, an entity and a struct.
#[test]
fn every_kind_of_value_crosses() {
    let Some(backend) = backend() else { return };
    let contract = "pub enum Mood { calm, cross, glad }
pub enum Order { rest, go(to: Vec3, fast: bool), say(words: string, times: int) }
pub struct Tally {
    count: int
    mood: Mood
    far: distance
}
pub trait Probe {
    fn poke(n: int, flag: bool, name: string, at: Vec3, mood: Mood, who: Entity, tally: Tally) -> Tally acts
    fn obey(order: Order) -> Order
    fn name_of(name: string, twice: bool) -> string
}
";
    let offerer = "component Dummy: Probe {
    sync var seen = 0
    sync var flagged = false
    sync var named = \"\"
    sync var high = 0m
    sync var mood_was = Mood.calm
    fn poke(n: int, flag: bool, name: string, at: Vec3, mood: Mood, who: Entity, tally: Tally) -> Tally acts {
        seen = n
        flagged = flag
        named = name
        high = at.y
        mood_was = mood
        return Tally(count: n + tally.count, mood: tally.mood, far: tally.far * 2)
    }
    fn obey(order: Order) -> Order {
        return match order {
            .rest => .say(\"resting\", times: 1)
            .go(to, fast) => .go(to, fast: !fast)
            .say(words, times) => .say(words, times: times + 1)
            else => .rest
        }
    }
    fn name_of(name: string, twice: bool) -> string {
        if twice { return \"{name}{name}\" }
        return name
    }
}
";
    let base = base(&backend, contract);
    let linked = link(&mut a_mod(&backend, &[("d.pta", offerer)], &[base]), "belt");
    let mut run = Run::new(&linked, host_with_thing(&backend, &linked));
    let args = Bytes::default()
        .int(-7)
        .byte(1)
        .text("ada")
        .float(1.0)
        .float(2.5)
        .float(-3.0)
        // An enum's case is a plain varint.
        .uint(2)
        // An entity: its handle and its lasting id.
        .uint(900)
        .uint(9000)
        // The struct, its fields in order.
        .int(40)
        .uint(1)
        .float(6.0)
        .done();
    assert_eq!(
        offered(&mut run, "Dummy.poke", &args),
        Bytes::default().int(33).uint(1).float(12.0).done()
    );
    let written = run
        .host()
        .written(THING, type_id("belt:dummy--public"))
        .last()
        .unwrap()
        .bytes
        .clone();
    assert_eq!(
        written,
        Bytes::default()
            .int(-7)
            .byte(1)
            .text("ada")
            .float(2.5)
            .uint(2)
            .done()
    );
    // An enum with values: its case, then that case's values and no other's.
    assert_eq!(
        offered(&mut run, "Dummy.obey", &Bytes::default().uint(0).done()),
        Bytes::default().uint(2).text("resting").int(1).done()
    );
    assert_eq!(
        offered(
            &mut run,
            "Dummy.obey",
            &Bytes::default()
                .uint(1)
                .float(1.0)
                .float(2.0)
                .float(3.0)
                .byte(0)
                .done()
        ),
        Bytes::default()
            .uint(1)
            .float(1.0)
            .float(2.0)
            .float(3.0)
            .byte(1)
            .done()
    );
    assert_eq!(
        offered(
            &mut run,
            "Dummy.obey",
            &Bytes::default().uint(2).text("hello").int(-3).done()
        ),
        Bytes::default().uint(2).text("hello").int(-2).done()
    );
    assert_eq!(
        offered(
            &mut run,
            "Dummy.name_of",
            &Bytes::default().text("io").byte(1).done()
        ),
        Bytes::default().text("ioio").done()
    );
}

// ---- the calling side ---------------------------------------------------------------

const FOLDER: &str = "examples/scripts/09-freeze-spell";

/// The example's frost nova as its own mod, `frostcraft`: the script as written,
/// the compiler's cooldown fixture, and the base library's surface.
fn nova(backend: &Arc<Backend>) -> Linked {
    let base = base(backend, &read(&format!("{FOLDER}/base__freezable.pta")));
    let mut db = a_mod(
        backend,
        &[
            ("frost_nova.pta", &read(&format!("{FOLDER}/frost_nova.pta"))),
            (
                "cooldown.pta",
                &read("crates/patina-db/tests/fixtures/cooldown.pta"),
            ),
        ],
        &[base],
    );
    link(&mut db, "frostcraft")
}

const CASTER: (u64, u64) = (7, 700);
const NOVA_EVENT: &str = "frostcraft:frost_nova.press.frostcraft.nova";

/// The frost nova builds, as written. It declares its press as a relay (a
/// predicted reaction that only raises an event) and the handler that hears it;
/// every system may call `Freezable.freeze` on whatever offers it.
#[test]
fn the_nova_builds_and_declares_its_press_and_its_calls() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    let decls = declared(&backend, &linked);
    let script = at(&decls, "script");
    // The relay: a reaction to the press, on the component's settings part.
    let relays = items(at(script, "predicted_handlers"));
    assert_eq!(relays.len(), 1);
    assert_eq!(
        uint(at(&relays[0], "function")),
        type_id("frostcraft::FrostNova.press@frostcraft:nova#relay")
    );
    assert_eq!(
        at(&relays[0], "trigger"),
        &Value::variant("Press", Value::str("frostcraft:nova"))
    );
    assert_eq!(
        at(&relays[0], "target"),
        &Value::variant("Component", Value::str("frost_nova--settings"))
    );
    assert!(items(at(&relays[0], "writes")).is_empty());
    assert_eq!(
        text(at(&relays[0], "name")),
        "FrostNova.on press(@frostcraft:nova)"
    );
    // The handler: the entity system hears the relay's event.
    let scopes = items(at(script, "handler_scopes"));
    let heard: Vec<&str> = scopes
        .iter()
        .flat_map(|s| items(at(s, "script_events")))
        .map(text)
        .collect();
    assert_eq!(heard, [NOVA_EVENT]);
    // What its systems may call: the trait's function, by the id every mod gives it.
    let calls = at(&decls, "calls");
    let systems = items(at(calls, "systems"));
    assert!(!systems.is_empty());
    for s in systems {
        assert_eq!(
            items(at(s, "calls")),
            [Value::variant(
                "Method",
                Value::Uint(method("base", "freeze"))
            )],
            "{}",
            text(at(s, "system"))
        );
    }
    // It offers nothing itself.
    assert!(items(at(calls, "offers")).is_empty());
    // One function for the trait's function, whoever offers.
    let thunks: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.starts_with("patina.trait."))
        .collect();
    assert_eq!(
        thunks,
        ["patina.trait.host_call", "patina.trait.Freezable.freeze"]
    );
}

/// The relay on each machine: on the server it raises the handler's event on the
/// presser's body, by its lasting id; on the presser's machine it does nothing.
#[test]
fn a_server_press_is_relayed_as_an_event() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    let host = |server: bool| {
        let mut h = Scripted::new();
        h.server = server;
        h.on("manifold:entity/entity#ref-of", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, args[0].i64() as u64);
            cx.u64(rp + 24, CASTER.1);
            Ok(vec![])
        });
        h.on("manifold:entity/messages#raise", ok);
        h
    };
    let relay = "FrostNova.press@frostcraft:nova#relay";
    let mut run = Run::new(&linked, host(true));
    run.predicted(relay, CASTER.0, Trigger::Press).unwrap();
    let raised = run.host().asked("manifold:entity/messages#raise");
    assert_eq!(raised.len(), 1);
    assert_eq!(
        raised[0].args[0],
        Val::I64(CASTER.1 as i64),
        "the lasting id"
    );
    assert_eq!(raised[0].depth, 1, "inside a server block");

    let mut run = Run::new(&linked, host(false));
    run.predicted(relay, CASTER.0, Trigger::Press).unwrap();
    assert!(
        run.host()
            .asked("manifold:entity/messages#raise")
            .is_empty()
    );
    assert!(run.host().asked("manifold:entity/entity#ref-of").is_empty());
}

/// The engine's packed rows for `rows`: each (handle, lasting id, place).
fn rows(rows: &[(u64, u64, [f64; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    // One space, which every pose is in.
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for (handle, id, at) in rows {
        out.extend_from_slice(&handle.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
        // present: pose.
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        for c in at {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&0f32.to_le_bytes());
        out.extend_from_slice(&0f32.to_le_bytes());
    }
    out
}

/// A call the nova made through the host: (entity, component, function, bytes).
type Called = (u64, u64, u64, Vec<u8>);
/// What a world holds: for each component type that offers, its entities, each
/// with its handle, its lasting id and where it is.
type Offering = Vec<(u64, Vec<(u64, u64, [f64; 3])>)>;

/// What the host was asked to find by: a trait and its shape, or these
/// component types.
#[derive(Clone, Debug, PartialEq)]
enum FoundBy {
    Trait(u64, u64),
    Components(Vec<u64>),
}

/// Each search the host was asked for, with whether it named a region.
type Asked = std::rc::Rc<std::cell::RefCell<Vec<(FoundBy, bool)>>>;

/// Answer the host's one search (`entity.offering`) with `things`, each its
/// entity's handle and lasting id and the component it is found by, in the order
/// the host would give them. By a trait: the things whose component is one of
/// `offering` (what the mods' declarations say offers it). By component types:
/// the things found by one of them.
fn finds(h: &mut Scripted, things: Vec<(u64, u64, u64)>, offering: Vec<u64>, asked: Asked) {
    h.on("manifold:entity/entity#offering", move |cx, args| {
        let (at, rp) = (args[0].i32() as u32, args[1].i32() as u32);
        let word = |cx: &patina_interp::scripted::Cx<'_>, a: u32| {
            u64::from_le_bytes(cx.mem.read(a, 8).unwrap().try_into().unwrap())
        };
        // `which`: its case, then at eight bytes its values.
        let by = match cx.mem.read(at, 1).unwrap()[0] {
            0 => FoundBy::Trait(word(cx, at + 8), word(cx, at + 16)),
            2 => {
                let list = word(cx, at + 8);
                let (ptr, n) = (list as u32, (list >> 32) as u32);
                FoundBy::Components((0..n).map(|i| word(cx, ptr + 8 * i)).collect())
            }
            other => panic!("a search by case {other}"),
        };
        // `space` follows: some when the search is of a region.
        let region = cx.mem.read(at + 24, 1).unwrap()[0] == 1;
        let found: Vec<u8> = things
            .iter()
            .filter(|(_, _, c)| match &by {
                FoundBy::Trait(..) => offering.contains(c),
                FoundBy::Components(types) => types.contains(c),
            })
            .flat_map(|(handle, id, c)| [*handle, *id, *c])
            .flat_map(u64::to_le_bytes)
            .collect();
        asked.borrow_mut().push((by, region));
        // ok(list): where the rows are, and how many.
        cx.list_at(rp, 0, 4, &found);
        cx.u32(rp + 8, found.len() as u32 / 24);
        Ok(vec![])
    });
}

/// Answer the host's search in a region for a mod that offers the trait nowhere
/// itself (`entity.offering-near`, rung 11 E7): every thing in `table`, nearest
/// first, each as a handle for the tick (here 1000 + its place in `table`), its
/// position, its distance, its offer and its lasting form (an entity's id).
fn finds_near(h: &mut Scripted, table: std::rc::Rc<Vec<(u64, u64, f64)>>, asked: Asked) {
    h.on("manifold:entity/entity#offering-near", move |cx, args| {
        let (at, rp) = (args[0].i32() as u32, args[1].i32() as u32);
        let word = |cx: &patina_interp::scripted::Cx<'_>, a: u32| {
            u64::from_le_bytes(cx.mem.read(a, 8).unwrap().try_into().unwrap())
        };
        assert_eq!(
            cx.mem.read(at, 1).unwrap()[0],
            0,
            "by the trait and its shape"
        );
        asked
            .borrow_mut()
            .push((FoundBy::Trait(word(cx, at + 8), word(cx, at + 16)), true));
        // found-thing { handle, position, distance, offer, lasting }: 88 bytes,
        // the lasting form `entity(id)` at 48 (its case) and 56.
        let mut found = Vec::new();
        for (i, (entity, offer, away)) in table.iter().enumerate() {
            let mut row = [0u8; 88];
            row[..8].copy_from_slice(&(1000 + i as u64).to_le_bytes());
            row[32..36].copy_from_slice(&(*away as f32).to_le_bytes());
            row[40..48].copy_from_slice(&offer.to_le_bytes());
            row[56..64].copy_from_slice(&entity.to_le_bytes());
            found.extend_from_slice(&row);
        }
        cx.list_at(rp, 0, 4, &found);
        cx.u32(rp + 8, table.len() as u32);
        Ok(vec![])
    });
}

/// A host for the nova's handler: the caster stands at the origin, the recharge is
/// ready, and the world holds what `offering` says: for each component type that
/// offers, its entities with where they are.
fn nova_host(
    offering: Offering,
    called: std::rc::Rc<std::cell::RefCell<Vec<Called>>>,
    asked: Asked,
) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    for local in ["frost_nova", "cooldown"] {
        h.parts
            .insert((CASTER.0, type_id(&format!("frostcraft:{local}"))), vec![]);
    }
    // radius 6 m, duration 5 s; the recharge's length.
    h.parts.insert(
        (CASTER.0, type_id("frostcraft:frost_nova--settings")),
        Bytes::default().float(6.0).float(5.0).done(),
    );
    h.parts.insert(
        (CASTER.0, type_id("frostcraft:cooldown--settings")),
        Bytes::default().float(1.0).done(),
    );
    h.on("manifold:entity/predicted#cooldown-ready-of", |_, _| {
        Ok(vec![Val::I32(1)])
    });
    h.on("manifold:entity/predicted#start-cooldown-of", ok);
    h.on("manifold:audio/sound-events#emit", ok);
    h.on("manifold:world/world-time#tick-rate", |_, _| {
        Ok(vec![Val::I32(40)])
    });
    // The caster's own row, for `entity.position`.
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.list_at(rp, 0, 4, &rows(&[(CASTER.0, CASTER.1, [0.0, 64.0, 0.0])]));
        Ok(vec![])
    });
    // What the host's search gives: every thing, nearest the caster first.
    let mut things: Vec<(u64, u64, u64, f64)> = offering
        .iter()
        .flat_map(|(t, at)| {
            at.iter().map(|(handle, id, p)| {
                let away = (p[0].powi(2) + (p[1] - 64.0).powi(2) + p[2].powi(2)).sqrt();
                (*handle, *id, *t, away)
            })
        })
        .collect();
    things.sort_by(|a, b| a.3.total_cmp(&b.3));
    let types: Vec<u64> = offering.iter().map(|(t, _)| *t).collect();
    finds(
        &mut h,
        things.iter().map(|t| (t.0, t.1, t.2)).collect(),
        types,
        std::rc::Rc::clone(&asked),
    );
    // What a search in a region finds, entity or block alike, by a handle the
    // engine knows the thing by: here, each thing's entity and component.
    let table: std::rc::Rc<Vec<(u64, u64, f64)>> =
        std::rc::Rc::new(things.iter().map(|t| (t.0, t.2, t.3)).collect());
    finds_near(&mut h, std::rc::Rc::clone(&table), asked);
    let on_found = std::rc::Rc::clone(&called);
    h.on("manifold:interop/calls#call-on", move |cx, args| {
        // subject: found(handle); the function; the arguments.
        assert_eq!(args[0], Val::I32(0), "a found thing");
        let (entity, component, _) = table[(args[1].i64() - 1000) as usize];
        on_found.borrow_mut().push((
            entity,
            component,
            args[6].i64() as u64,
            cx.bytes(args[7], args[8]),
        ));
        let rp = args[9].i32() as u32;
        cx.list_at(rp, 0, 4, &[]);
        Ok(vec![])
    });
    h.on("manifold:interop/calls#call", move |cx, args| {
        // target: offer(entity, component); the function; the arguments.
        assert_eq!(args[0], Val::I32(2), "an offer target");
        called.borrow_mut().push((
            args[1].i64() as u64,
            args[2].i64() as u64,
            args[3].i64() as u64,
            cx.bytes(args[4], args[5]),
        ));
        let rp = args[6].i32() as u32;
        cx.list_at(rp, 0, 4, &[]);
        Ok(vec![])
    });
    h
}

/// The nova's handler, heard a tick after the press: the recharge, the cue at the
/// caster, then every thing in range that offers `Freezable`, whichever mod's,
/// nearest first across what offers, each asked to freeze for the duration.
#[test]
fn the_nova_freezes_what_any_mod_offers_nearest_first() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    let (belt, lamp) = (type_id("beltworks:conveyor"), type_id("lights:lamp"));
    let called: std::rc::Rc<std::cell::RefCell<Vec<Called>>> = Default::default();
    let asked: Asked = Default::default();
    let h = nova_host(
        vec![
            // Each type's rows come nearest first, as the engine gives them.
            (
                belt,
                vec![(31, 3100, [2.0, 64.0, 0.0]), (32, 3200, [0.0, 64.0, 5.0])],
            ),
            (
                lamp,
                vec![(41, 4100, [1.0, 64.0, 0.0]), (42, 4200, [3.0, 64.0, 0.0])],
            ),
        ],
        std::rc::Rc::clone(&called),
        std::rc::Rc::clone(&asked),
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("FrostNova", &format!("on.{NOVA_EVENT}"), CASTER, (0, 0))
        .unwrap();
    let freeze = method("base", "freeze");
    let five = Bytes::default().float(5.0).done();
    assert_eq!(
        *called.borrow(),
        [
            (41, lamp, freeze, five.clone()),
            (31, belt, freeze, five.clone()),
            (42, lamp, freeze, five.clone()),
            (32, belt, freeze, five),
        ],
        "nearest first, whoever offers"
    );
    // One search, whatever the number of types that offer: by the trait (its mod
    // and name) and the shape the nova was built against, around the caster.
    assert_eq!(
        *asked.borrow(),
        [(
            FoundBy::Trait(type_id("base::Freezable"), example_shape()),
            true
        )]
    );
    assert_eq!(
        run.host()
            .asked("manifold:entity/predicted#start-cooldown-of")
            .len(),
        1
    );
    assert_eq!(
        run.host().asked("manifold:audio/sound-events#emit").len(),
        1
    );
}

/// A thing is one offering component of one entity: an entity that carries two
/// components that offer the trait is two things, each asked on its own.
#[test]
fn an_entity_with_two_offering_components_is_two_things() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    let (belt, lamp) = (type_id("beltworks:conveyor"), type_id("lights:lamp"));
    let called: std::rc::Rc<std::cell::RefCell<Vec<Called>>> = Default::default();
    let both = vec![(31, 3100, [2.0, 64.0, 0.0])];
    let h = nova_host(
        vec![(belt, both.clone()), (lamp, both)],
        std::rc::Rc::clone(&called),
        Default::default(),
    );
    let mut run = Run::new(&linked, h);
    run.dispatch("FrostNova", &format!("on.{NOVA_EVENT}"), CASTER, (0, 0))
        .unwrap();
    let mut asked: Vec<(u64, u64)> = called.borrow().iter().map(|c| (c.0, c.1)).collect();
    asked.sort_unstable();
    let mut wanted = vec![(31, belt), (31, lamp)];
    wanted.sort_unstable();
    assert_eq!(asked, wanted, "the one entity, once for each component");
}

/// With nothing that offers, the nova finds nothing and nothing fails; what the
/// host refuses of a call fails the run at the call, with its reason.
#[test]
fn nothing_offered_is_nothing_found_and_a_refused_call_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    let called: std::rc::Rc<std::cell::RefCell<Vec<Called>>> = Default::default();
    let asked: Asked = Default::default();
    let mut run = Run::new(
        &linked,
        nova_host(
            vec![],
            std::rc::Rc::clone(&called),
            std::rc::Rc::clone(&asked),
        ),
    );
    run.dispatch("FrostNova", &format!("on.{NOVA_EVENT}"), CASTER, (0, 0))
        .unwrap();
    assert!(called.borrow().is_empty());
    assert_eq!(asked.borrow().len(), 1, "one search, which finds nothing");

    let belt = type_id("beltworks:conveyor");
    let mut h = nova_host(
        vec![(belt, vec![(31, 3100, [2.0, 64.0, 0.0])])],
        std::rc::Rc::clone(&called),
        Default::default(),
    );
    // call-error::unavailable(text).
    h.on("manifold:interop/calls#call-on", |cx, args| {
        let rp = args[9].i32() as u32;
        cx.u8(rp, 1);
        cx.list_at(rp + 4, 2, 4, b"`beltworks::Conveyor.freeze` is disabled");
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    assert!(
        run.dispatch("FrostNova", &format!("on.{NOVA_EVENT}"), CASTER, (0, 0))
            .is_err()
    );
    assert_eq!(
        run.host().failing,
        ["a call through a trait: it can't be called: `beltworks::Conveyor.freeze` is disabled"]
    );
}

/// A thing of the mod's own goes straight to its component's function; only
/// another mod's goes through the host. A trait that is not `pub` never asks the
/// host anything: its offerers are the mod's own, known when it is built.
#[test]
fn the_mods_own_things_are_called_directly() {
    let Some(backend) = backend() else { return };
    let own = "component Puddle: Freezable {
    sync var iced = false
    pub fn freeze(duration: time) acts { iced = true }
}
component Caster {
    sync var found = 0
    on use(by: Entity) {
        let all = world.all(Freezable)
        found = all.count
        for thing in all {
            thing.freeze(2s)
        }
    }
}
";
    // `pub`, a dependency's: the host says who offers, the mod's own among them.
    let base = base(&backend, FREEZABLE);
    let linked = link(
        &mut a_mod(&backend, &[("p.pta", own)], &[base]),
        "frostcraft",
    );
    let (puddle, belt) = (type_id("frostcraft:puddle"), type_id("beltworks:conveyor"));
    let called: std::rc::Rc<std::cell::RefCell<Vec<Called>>> = Default::default();
    let asked: Asked = Default::default();
    let host = |called: &std::rc::Rc<std::cell::RefCell<Vec<Called>>>, types: Vec<u64>| {
        let mut h = Scripted::new();
        h.server = true;
        for local in ["caster", "caster--public"] {
            h.parts.insert(
                (CASTER.0, type_id(&format!("frostcraft:{local}"))),
                Bytes::default().int(0).done(),
            );
        }
        h.parts
            .insert((CASTER.0, type_id("frostcraft:caster")), vec![]);
        // The puddle is entity 51.
        h.parts.insert((51, puddle), vec![]);
        h.parts.insert(
            (51, type_id("frostcraft:puddle--public")),
            Bytes::default().byte(0).done(),
        );
        // The puddle is entity 51, the other mod's conveyor entity 31; the host
        // gives them in the order of their components' ids.
        let things = types
            .iter()
            .map(|t| {
                if *t == puddle {
                    (51, 5100, *t)
                } else {
                    (31, 3100, *t)
                }
            })
            .collect();
        finds(&mut h, things, types, std::rc::Rc::clone(&asked));
        let into = std::rc::Rc::clone(called);
        h.on("manifold:interop/calls#call", move |cx, args| {
            into.borrow_mut().push((
                args[1].i64() as u64,
                args[2].i64() as u64,
                args[3].i64() as u64,
                cx.bytes(args[4], args[5]),
            ));
            cx.list_at(args[6].i32() as u32, 0, 4, &[]);
            Ok(vec![])
        });
        // The loop is one `call-each` for the other mod's things [lists-seams S6].
        let into = std::rc::Rc::clone(called);
        call_each_as_calls(&mut h, move |entity, component, method, bytes| {
            into.borrow_mut().push((entity, component, method, bytes));
        });
        h
    };
    // The types go in the order of their ids, each type's entities by theirs.
    let mut types = vec![puddle, belt];
    types.sort_unstable();
    let mut run = Run::new(&linked, host(&called, types));
    run.dispatch("Caster", "use", CASTER, (5, 50)).unwrap();
    assert_eq!(
        *called.borrow(),
        [(
            31,
            belt,
            method("base", "freeze"),
            Bytes::default().float(2.0).done()
        )],
        "only the other mod's thing goes through the host"
    );
    assert_eq!(
        run.host()
            .written(51, type_id("frostcraft:puddle--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().byte(1).done(),
        "the puddle's own function ran on its frames"
    );
    assert_eq!(
        run.host()
            .written(CASTER.0, type_id("frostcraft:caster--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().int(2).done(),
        "two things found"
    );

    // The same with a trait only this mod can name: no question to the host, no
    // call through it, and the puddle is found and frozen all the same.
    let private = format!("{}{own}", FREEZABLE.replace("pub trait", "trait"));
    let linked = link(
        &mut a_mod(&backend, &[("p.pta", &private)], &[]),
        "frostcraft",
    );
    assert!(
        linked
            .pir
            .imports
            .iter()
            .all(|i| !i.module.contains("interop/calls")),
        "nothing asked of the host about a trait only this mod can name"
    );
    called.borrow_mut().clear();
    let mut run = Run::new(&linked, host(&called, vec![puddle]));
    run.dispatch("Caster", "use", CASTER, (5, 50)).unwrap();
    assert!(called.borrow().is_empty());
    assert_eq!(
        asked.borrow().last(),
        Some(&(FoundBy::Components(vec![puddle]), false)),
        "the search is by the mod's own offering components"
    );
    assert_eq!(
        run.host()
            .written(51, type_id("frostcraft:puddle--public"))
            .last()
            .unwrap()
            .bytes,
        Bytes::default().byte(1).done()
    );
}

/// `match.pta` of the frost staff builds: a match on what an entity is asks the
/// host's players whether it is one's body.
#[test]
fn a_match_on_an_entity_builds_and_asks_who_the_players_are() {
    let Some(backend) = backend() else { return };
    let mut db = a_mod(
        &backend,
        &[
            (
                "match.pta",
                &read("examples/scripts/12-frost-staff/match.pta"),
            ),
            (
                "cooldown.pta",
                &read("crates/patina-db/tests/fixtures/cooldown.pta"),
            ),
            (
                "effects.pta",
                &read("crates/patina-db/tests/fixtures/effects.pta"),
            ),
        ],
        &[],
    );
    let linked = link(&mut db, "game");
    assert!(linked.pir.function("patina.host.find_player").is_some());
}

// ---- what it costs ------------------------------------------------------------------
//
// Printed for the report (`--nocapture`); what is asserted is the structure the
// numbers rest on: one function per trait function called, whoever offers; one
// question and one search per offering type; nothing at all in a mod with no trait.

/// Each function's body in the core module, by name (as the grapple's cost test
/// reads them).
fn sizes(core: &[u8]) -> Vec<(String, usize)> {
    use wasmparser::{Name, Parser, Payload};
    let mut imported = 0u32;
    let mut bodies = Vec::new();
    let mut names = std::collections::BTreeMap::new();
    for p in Parser::new(0).parse_all(core) {
        match p.unwrap() {
            Payload::ImportSection(r) => {
                for i in r.into_imports() {
                    if matches!(i.unwrap().ty, wasmparser::TypeRef::Func(_)) {
                        imported += 1;
                    }
                }
            }
            Payload::CodeSectionEntry(b) => bodies.push(b.range().len()),
            Payload::CustomSection(c) if c.name() == "name" => {
                if let wasmparser::KnownCustom::Name(r) = c.as_known() {
                    for n in r {
                        if let Ok(Name::Function(m)) = n {
                            for x in m {
                                let x = x.unwrap();
                                names.insert(x.index, x.name.to_string());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    bodies
        .into_iter()
        .enumerate()
        .map(|(i, n)| {
            let name = names
                .get(&(i as u32 + imported))
                .cloned()
                .unwrap_or_default();
            (name, n)
        })
        .collect()
}

fn size_of(linked: &Linked, name: &str) -> Option<usize> {
    sizes(&linked.core)
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, b)| *b)
}

/// What `b` has that `a` has not, printed: the modules' sizes, and each function
/// that is new or of another size. The core module's growth.
fn grown(label: &str, a: &Linked, b: &Linked) -> i64 {
    let (sa, sb) = (sizes(&a.core), sizes(&b.core));
    let by = |x: usize, y: usize| y as i64 - x as i64;
    eprintln!(
        "{label}: core {} -> {} bytes ({:+}), component {} -> {} ({:+})",
        a.core.len(),
        b.core.len(),
        by(a.core.len(), b.core.len()),
        a.component.len(),
        b.component.len(),
        by(a.component.len(), b.component.len()),
    );
    let mut bodies = 0i64;
    for (name, n) in &sb {
        match sa.iter().find(|(x, _)| x == name) {
            Some((_, was)) if was == n => {}
            Some((_, was)) => {
                bodies += by(*was, *n);
                eprintln!("    {name}: {was} -> {n} B");
            }
            None => {
                bodies += *n as i64;
                eprintln!("    {name}: {n} B (new)");
            }
        }
    }
    for (name, n) in &sa {
        if !sb.iter().any(|(x, _)| x == name) {
            bodies -= *n as i64;
            eprintln!("    {name}: {n} B (gone)");
        }
    }
    eprintln!(
        "    bodies {bodies:+} B; the rest (types, tables, names, data) {:+} B",
        by(a.core.len(), b.core.len()) - bodies
    );
    by(a.core.len(), b.core.len())
}

fn functions<'l>(linked: &'l Linked, prefix: &str) -> Vec<&'l str> {
    linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.starts_with(prefix))
        .collect()
}

fn asks_the_host_about_calls(linked: &Linked) -> bool {
    linked
        .pir
        .imports
        .iter()
        .any(|i| i.module.contains("interop/calls"))
}

const PUDDLE: &str = "component Puddle: Freezable {
    sync var iced = false
    pub fn freeze(duration: time) acts { iced = true }
}
";

const POND: &str = "component Pond: Freezable {
    sync var iced = false
    pub fn freeze(duration: time) acts { iced = true }
}
";

/// A component whose `on use` is `body`.
fn caster(name: &str, body: &str) -> String {
    format!(
        "component {name} {{\n    sync var found = 0\n    on use(by: Entity) {{\n{body}\n    }}\n}}\n"
    )
}

/// What calling through a trait costs the caller in code: the shared part (who
/// offers, the search, the merge, the call through the host), each trait function
/// called (one switch, whoever offers), and each offerer of the mod's own in a
/// switch.
#[test]
fn the_cost_of_a_trait_in_code_for_the_caller() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let built = |text: &str| {
        link(
            &mut a_mod(&backend, &[("c.pta", text)], std::slice::from_ref(&base)),
            "frostcraft",
        )
    };
    let none = built(&caster("Caster", "        found += 1"));
    assert!(functions(&none, "patina.trait.").is_empty());
    assert!(functions(&none, "patina.query.").is_empty());
    assert!(!asks_the_host_about_calls(&none), "no trait, no cost");

    let one = built(&caster(
        "Caster",
        "        found += 1\n        for thing in world.all(Freezable) {\n            thing.freeze(2s)\n        }",
    ));
    let two = built(&caster(
        "Caster",
        "        found += 1\n        for thing in world.all(Freezable) {\n            thing.freeze(2s)\n            if thing.is_frozen() {\n                found += 1\n            }\n        }",
    ));
    let near = built(&caster(
        "Caster",
        "        found += 1\n        for thing in world.all(Freezable, within: 6m, of: entity.position) {\n            thing.freeze(2s)\n        }",
    ));
    assert_eq!(
        functions(&one, "patina.trait.Freezable."),
        ["patina.trait.Freezable.freeze"]
    );
    assert_eq!(
        functions(&two, "patina.trait.Freezable."),
        [
            "patina.trait.Freezable.freeze",
            "patina.trait.Freezable.is_frozen"
        ]
    );
    eprintln!("== the caller ==");
    let shared = grown(
        "a caster that asks the world for what offers a trait and calls one function on each (against the same caster doing neither)",
        &none,
        &one,
    );
    let method = grown("a second trait function called", &one, &two);
    grown(
        "the same one call, the search within a distance of a place instead of everywhere",
        &one,
        &near,
    );

    // The mod's own offerers in the switch: a trait only this mod can name, so
    // nothing here is the offering side's.
    let private = FREEZABLE.replace("pub trait", "trait");
    let call_both = "        found += 1\n        for thing in world.all(Freezable) {\n            thing.freeze(2s)\n            if thing.is_frozen() {\n                found += 1\n            }\n        }";
    let alone = |text: &str| link(&mut a_mod(&backend, &[("c.pta", text)], &[]), "frostcraft");
    let plain_pond = POND
        .replace("Pond: Freezable", "Pond")
        .replace(") acts {", ") {");
    let own1 = alone(&format!(
        "{private}{}{PUDDLE}{plain_pond}",
        caster("Caster", call_both)
    ));
    let own2 = alone(&format!(
        "{private}{}{PUDDLE}{POND}",
        caster("Caster", call_both)
    ));
    assert!(!asks_the_host_about_calls(&own2));
    let offerer = grown(
        "a second offerer of the mod's own (a trait that is not `pub`; against the same component not offering)",
        &own1,
        &own2,
    );
    eprintln!(
        "the switch `patina.trait.Freezable.freeze`: {:?} B with one offerer of the mod's own, {:?} B with two; `is_frozen`: {:?} and {:?}",
        size_of(&own1, "patina.trait.Freezable.freeze"),
        size_of(&own2, "patina.trait.Freezable.freeze"),
        size_of(&own1, "patina.trait.Freezable.is_frozen"),
        size_of(&own2, "patina.trait.Freezable.is_frozen"),
    );
    eprintln!(
        "the caller: once and the first function {shared} B, a function more {method} B, an own offerer more {offerer} B in all"
    );
    for f in ["freeze", "is_frozen"] {
        let name = format!("patina.trait.Freezable.{f}");
        gate(
            &format!("an offerer of the mod's own in the switch of `{f}`"),
            size_of(&own2, &name).unwrap() as i64 - size_of(&own1, &name).unwrap() as i64,
            40,
        );
    }
}

/// What offering a trait costs the offerer in code: the shared part (the calls
/// export's arms, the `#is` and key functions), each offered function's entry, and
/// a default copied in.
#[test]
fn the_cost_of_a_trait_in_code_for_the_offerer() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let built = |text: &str| {
        link(
            &mut a_mod(&backend, &[("b.pta", text)], std::slice::from_ref(&base)),
            "beltworks",
        )
    };
    let conveyor = |head: &str, own: &str| {
        let acts = if head.is_empty() { "" } else { " acts" };
        format!(
            "component Conveyor{head} {{\n    sync var frozen = false\n    pub fn freeze(duration: time){acts} {{ frozen = true }}\n{own}}}\n"
        )
    };
    let crate_of = |head: &str| {
        let acts = if head.is_empty() { "" } else { " acts" };
        format!(
            "component Crate{head} {{\n    var n = 0\n    pub fn freeze(duration: time){acts} {{ n += 1 }}\n}}\n"
        )
    };
    let plain = built(&conveyor("", ""));
    assert!(functions(&plain, "patina.offer.").is_empty());
    assert!(!asks_the_host_about_calls(&plain), "no trait, no cost");
    let offering = built(&conveyor(": Freezable", ""));
    let own = built(&conveyor(
        ": Freezable",
        "    pub fn is_frozen() -> bool => frozen\n",
    ));
    let beside = built(&(conveyor(": Freezable", "") + &crate_of("")));
    let both = built(&(conveyor(": Freezable", "") + &crate_of(": Freezable")));
    eprintln!("== the offerer ==");
    let first = grown(
        "a component that offers a trait of two functions, one left to the default (against the same component not offering)",
        &plain,
        &offering,
    );
    grown(
        "its own `is_frozen` in place of the default",
        &offering,
        &own,
    );
    let second = grown(
        "a second offering component (against the same component beside it, not offering)",
        &beside,
        &both,
    );
    eprintln!(
        "the offerer: the first offering component {first} B of core module, a second {second} B"
    );
    // Offered to the host: each function of the trait, and nothing hidden beside
    // them (that the component offers the trait is a declaration, not a function).
    assert_eq!(
        functions(&offering, "patina.offer.").len(),
        2,
        "{:?}",
        functions(&offering, "patina.offer.")
    );
}

/// A function that takes a thing is one body, whatever offers: the thing carries
/// who it is, and the call inside goes through the trait's switch.
#[test]
fn a_function_that_takes_a_thing_is_one_body() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let text = format!(
        "component Caster {{\n    sync var found = 0\n    fn chill(thing: Freezable) {{\n        thing.freeze(1s)\n    }}\n    on use(by: Entity) {{\n        for thing in world.all(Freezable) {{\n            chill(thing)\n        }}\n    }}\n}}\n{PUDDLE}{POND}"
    );
    let linked = link(
        &mut a_mod(&backend, &[("c.pta", &text)], &[base]),
        "frostcraft",
    );
    let bodies: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .filter(|n| n.contains("chill"))
        .collect();
    assert_eq!(bodies, ["Caster.chill"]);
    eprintln!(
        "a function taking a `Freezable`, two offerers in the mod and any number outside: one body, {:?} B",
        size_of(&linked, "Caster.chill")
    );
}

/// What one nova asks of the host, by how many component types offer (K) and how
/// many things are in range (N): one search, whatever K is, and one call per thing;
/// and the steps it runs.
#[test]
fn what_one_nova_asks_of_the_host() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    eprintln!("== one nova ==");
    let mut steps = Vec::new();
    for (k, each) in [
        (0usize, 0usize),
        (1, 1),
        (1, 2),
        (2, 1),
        (2, 2),
        (8, 4),
        (64, 1),
    ] {
        let offering: Offering = (0..k)
            .map(|t| {
                let things = (0..each)
                    .map(|i| {
                        let n = (t * each + i) as u64;
                        (100 + n, 10_000 + n, [0.05 * (n as f64 + 1.0), 64.0, 0.0])
                    })
                    .collect();
                (type_id(&format!("mod{t}:thing")), things)
            })
            .collect();
        let called: std::rc::Rc<std::cell::RefCell<Vec<Called>>> = Default::default();
        let mut run = Run::new(
            &linked,
            nova_host(offering, std::rc::Rc::clone(&called), Default::default()),
        );
        let before = run.m.fuel;
        run.dispatch("FrostNova", &format!("on.{NOVA_EVENT}"), CASTER, (0, 0))
            .unwrap();
        let fuel = before - run.m.fuel;
        let asked = (
            run.host()
                .asked("manifold:entity/entity#offering-near")
                .len(),
            run.host().asked("manifold:interop/calls#call-on").len(),
        );
        assert_eq!(asked, (1, k * each), "K = {k}, N = {}", k * each);
        eprintln!(
            "K = {k} offering types, N = {} things: 1 search, {} calls ({} host calls for the things); {fuel} steps",
            k * each,
            k * each,
            1 + k * each,
        );
        steps.push(((k, k * each), fuel));
    }
    // A search is one of the engine's region queries, of which a mod has 64 a tick.
    eprintln!(
        "region queries a cast: 1, whatever the number of offering types (it was one for each). 64 casts in one tick meet the engine's 64."
    );
    let at = |k: usize, n: usize| steps.iter().find(|(key, _)| *key == (k, n)).unwrap().1 as i64;
    eprintln!(
        "steps: nothing offered {}; a thing more of one type {:+}; a type more with as many things {:+}",
        at(0, 0),
        at(1, 2) - at(1, 1),
        at(2, 2) - at(1, 2),
    );
}

/// Every part the mod `id` declares, fresh, on `entity`.
fn fresh_as(host: &mut Scripted, decls: &Value, id: &str, entity: u64) {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            let local = text(at(c, "local_id"));
            host.parts.insert(
                (entity, type_id(&format!("{id}:{local}"))),
                default_of(decls, local),
            );
        }
    }
}

/// A built mod by what its bytes are: the core module's sections (its data split
/// into the declarations and the rest, which is words), the two names sections,
/// and what wraps the core module into a component.
fn listing(linked: &Linked) -> Vec<(&'static str, usize)> {
    use wasmparser::{Parser, Payload};
    let mut core: std::collections::BTreeMap<&'static str, usize> = Default::default();
    for p in Parser::new(0).parse_all(&linked.core) {
        let (key, n) = match p.unwrap() {
            Payload::TypeSection(r) => ("types", r.range().len()),
            Payload::ImportSection(r) => ("imports", r.range().len()),
            Payload::FunctionSection(r) => ("function table", r.range().len()),
            Payload::ExportSection(r) => ("exports", r.range().len()),
            Payload::GlobalSection(r) => ("globals", r.range().len()),
            Payload::CodeSectionStart { range, .. } => ("code", range.len()),
            Payload::DataSection(r) => ("data", r.range().len()),
            Payload::CustomSection(c) => match c.name() {
                "name" => ("names (core)", c.range().len()),
                "manifold.debug" => ("debug section", c.range().len()),
                _ => ("other", c.range().len()),
            },
            _ => continue,
        };
        *core.entry(key).or_default() += n;
    }
    // The component's own custom sections: those outside every module in it.
    let (mut depth, mut component_names, mut reload_shape) = (0u32, 0usize, 0usize);
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 => match c.name() {
                "component-name" => component_names += c.range().len(),
                "patina:reload-shape" => reload_shape += c.range().len(),
                _ => {}
            },
            _ => {}
        }
    }
    let get = |k: &str| core.get(k).copied().unwrap_or(0);
    let data = get("data");
    let declarations = linked.manifold().declarations.len().min(data);
    let named = [
        "code",
        "imports",
        "types",
        "function table",
        "exports",
        "globals",
        "names (core)",
        "debug section",
    ];
    let mut out: Vec<(&'static str, usize)> = vec![
        ("code", get("code")),
        ("words", data - declarations),
        ("declarations", declarations),
        ("imports", get("imports")),
        (
            "types, function table, exports, globals",
            get("types") + get("function table") + get("exports") + get("globals"),
        ),
        ("names (core)", get("names (core)")),
        ("names (component)", component_names),
        ("debug section", get("debug section")),
        ("reload shape", reload_shape),
    ];
    let core_rest = linked.core.len() - data - named.iter().map(|k| get(k)).sum::<usize>();
    out.push(("the core module's other bytes", core_rest));
    out.push((
        "the component's wrapping",
        linked.component.len() - linked.core.len() - component_names - reload_shape,
    ));
    out.push(("all", linked.component.len()));
    out.push((
        "all without names",
        linked.component.len() - get("names (core)") - component_names,
    ));
    out
}

fn print_listing(label: &str, linked: &Linked) {
    let rows = listing(linked);
    let all = linked.component.len() as f64;
    eprintln!("{label}:");
    for (what, n) in rows {
        eprintln!("    {what}: {n} B ({:.0}%)", 100.0 * n as f64 / all);
    }
}

/// What `b` has that `a` has not, by what the bytes are.
fn print_grown(label: &str, a: &Linked, b: &Linked) {
    let (la, lb) = (listing(a), listing(b));
    let parts: Vec<String> = la
        .iter()
        .zip(&lb)
        .filter(|((_, x), (_, y))| x != y)
        .map(|((what, x), (_, y))| format!("{what} {:+}", *y as i64 - *x as i64))
        .collect();
    eprintln!("{label}: {}", parts.join("; "));
}

/// The rung's two mods as the end-to-end test builds them: the scripts of
/// `tests/mods/patina-nova` and `patina-belt` against the base library's trait (the
/// example's `base__freezable.pta`, base-logic's as it shows it). The nova's
/// `cooldown.pta` is the compiler's fixture, a component of its own mod: the test mod
/// takes base-logic's, across mods (ladder-on-base).
fn test_mod(backend: &Arc<Backend>, name: &str, scripts: &[&str]) -> Linked {
    let trait_text = read(&format!("{FOLDER}/base__freezable.pta"));
    let surface = a_mod(backend, &[("freezable.pta", &trait_text)], &[]).interface("base-standins");
    let texts: Vec<(String, String)> = scripts
        .iter()
        .map(|s| {
            (
                s.to_string(),
                if *s == "cooldown.pta" {
                    read("crates/patina-db/tests/fixtures/cooldown.pta")
                } else {
                    read(&format!("tests/mods/{name}/scripts/{s}"))
                },
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = texts
        .iter()
        .map(|(n, t)| (n.as_str(), t.as_str()))
        .collect();
    let mut db = a_mod(backend, &files, &[surface]);
    // The test mod's own keys, which its `actions.ron` declares.
    let mut catalog = patina_sema::Assets::parse(&format!(
        "{}\naction patina-nova:nova\naction patina-nova:census\naction patina-nova:bare\n",
        read("examples/assets.txt")
    ));
    patina_manifold::assets::finish(&mut catalog);
    db.set_assets(catalog);
    link(&mut db, name)
}

/// What a built mod is made of, and what each change of the two cost tests above
/// adds, by the kind of byte: printed for the plan's tables.
#[test]
fn what_a_mods_bytes_are() {
    let Some(backend) = backend() else { return };
    eprintln!("== a mod by what its bytes are ==");
    let nova = test_mod(
        &backend,
        "patina-nova",
        &[
            "frost_nova.pta",
            "puddle.pta",
            "census.pta",
            "bare.pta",
            "cooldown.pta",
        ],
    );
    print_listing("patina-nova", &nova);
    let belt = test_mod(
        &backend,
        "patina-belt",
        &["conveyor.pta", "crate.pta", "belt_log.pta"],
    );
    print_listing("patina-belt", &belt);

    // The caller's steps, as `the_cost_of_a_trait_in_code_for_the_caller` builds them.
    let base = base(&backend, FREEZABLE);
    let built = |text: &str| {
        link(
            &mut a_mod(&backend, &[("c.pta", text)], std::slice::from_ref(&base)),
            "frostcraft",
        )
    };
    let none = built(&caster("Caster", "        found += 1"));
    let one = built(&caster(
        "Caster",
        "        found += 1\n        for thing in world.all(Freezable) {\n            thing.freeze(2s)\n        }",
    ));
    let two = built(&caster(
        "Caster",
        "        found += 1\n        for thing in world.all(Freezable) {\n            thing.freeze(2s)\n            if thing.is_frozen() {\n                found += 1\n            }\n        }",
    ));
    print_listing("a caster with no trait", &none);
    print_grown("the caller's first trait call", &none, &one);
    print_grown("a second trait function called", &one, &two);

    // The offerer's, as `the_cost_of_a_trait_in_code_for_the_offerer` builds them.
    let built = |text: &str| {
        link(
            &mut a_mod(&backend, &[("b.pta", text)], std::slice::from_ref(&base)),
            "beltworks",
        )
    };
    let conveyor = |head: &str| {
        let acts = if head.is_empty() { "" } else { " acts" };
        format!(
            "component Conveyor{head} {{\n    sync var frozen = false\n    pub fn freeze(duration: time){acts} {{ frozen = true }}\n}}\n"
        )
    };
    let crate_of = |head: &str| {
        let acts = if head.is_empty() { "" } else { " acts" };
        format!(
            "component Crate{head} {{\n    var n = 0\n    pub fn freeze(duration: time){acts} {{ n += 1 }}\n}}\n"
        )
    };
    let plain = built(&conveyor(""));
    let offering = built(&conveyor(": Freezable"));
    let beside = built(&(conveyor(": Freezable") + &crate_of("")));
    let both = built(&(conveyor(": Freezable") + &crate_of(": Freezable")));
    print_grown("a first offering component", &plain, &offering);
    print_grown("a second offering component", &beside, &both);

    // The budgets: each in bytes of a shipped component (one without its names).
    let part = |l: &Linked, what: &str| {
        listing(l)
            .iter()
            .find(|(k, _)| *k == what)
            .map(|(_, n)| *n as i64)
            .unwrap()
    };
    let shipped = |l: &Linked| part(l, "all without names");
    // Nothing unused costs a byte (rung 9): neither mod has a timer, a spawn, a
    // range or a list function. The belt is byte for byte what it was before those
    // were built. The nova is 43 bytes more (it was 39,850 and 30,550), and uses
    // what they are: it searches the world and reads a position, and those two
    // calls now say in words what the engine's `too-large` means there.
    //
    // From engine `be7276d08` each is 2 bytes more (39,893 and 30,593; 29,858 and
    // 22,392 before it): that engine's declarations end with a mod's timers and
    // the system that runs them, and a mod with none says so in a byte each. The
    // compiler before `on every` moved onto the engine's timers gives the same
    // bytes against that engine: no code of either mod changed.
    //
    // From engine `dc0f507761` the nova is 30 bytes more and the belt 18 (39,895 and
    // 30,595; 29,860 and 22,394 before it), all in their declarations: each
    // component declaration ends with its collections' default records (E9a),
    // none here, a byte each. Rung 10's compiler at its last commit before that
    // engine (`11e5edc`) gives the same bytes against it.
    //
    // From engines `538e84f47` and `6ca32c3db` (rung 11's E6 to E8, then E2, E3
    // and 3b) the nova is 1,156 bytes more and 1,072 shipped, the belt 1,156 and
    // 1,072 (39,925 and 30,625; 29,878 and 22,412 before them), in the contract
    // the component carries: rung 11's compiler at `56d2a54`, before it built on
    // those, gives the same bytes against engine `3767329359`. The nova offers the trait itself (its puddle), so it searches
    // as it did, and no code of either mod changed.
    //
    // From rung 13 (after engine stage 2) a mod walks only the kinds of host event
    // it declares: the nova no longer carries a case for each of the engine's 31
    // (41,081 and 31,697 before, 41,174 and 31,790 against engine `ff43d974f7`).
    // Re-set by the orchestrator for that cause, 2026-11-17.
    //
    // From engine `07155eef37` (E13, feature `player_lookup`) a player is found by
    // the host directly, by body, lasting id or connection, not in the list of
    // everyone connected: 31 bytes less, 39 shipped (37,177 and 28,051 before).
    // Re-set by the orchestrator, 2026-11-17.
    //
    // From engine `8593242cec` (D07) the declarations are v16 and end with the
    // payload shapes a mod was built against: an empty list is one byte (37,146
    // and 28,012 before). Re-pinned by the batch integration, 2026-11-19.
    // N06: the declarations claim the payload shapes the nova's code reads,
    // `host-events`, 39 bytes and the id's length (37,147 and 28,013 before).
    // From perf-opt-1 (2026-11-19) the optimiser folds its code: 41 bytes less in
    // both forms (37,146 and 28,012 before); then its int operations with a constant
    // operand check only what can overflow: 20 less (37,105 and 27,971 before); then
    // its small functions are inlined where they are called: 37 more (37,085 and
    // 27,951 before); then the tidy after inlining: 9 less (37,122 and 27,988
    // before).
    // Batch B (2026-11-19): perf-opt-1's figures (against `d3bc73a70b`) plus D07's
    // byte and the N06 claims above, against `ef041bfd4f`; the belt likewise.
    // defects-c, 2026-11-19 (37,164 and 28,030 before): a reading the engine
    // refuses fails the run in the engine's words (D50), 246 bytes, 221 shipped:
    // its readings say a refusal through one function for their error type, and
    // test for it where they read. And every mod's allocator says why it failed
    // when a run needs more memory than it may have, while `cabi_realloc` keeps an
    // allocator of its own that only traps (D61): 196 bytes, 174 shipped.
    // D09 (37,606 and 28,425 before): built here with no ledger, every part is a draft
    // of 1, which the shape the component carries marks and the declarations list
    // (the engine's E1): 206 bytes, the same shipped.
    // perf/cost-items (37,812 and 28,631 before): the write-back's compare eight
    // bytes at a time, then four (criterion 4's C04), 83 bytes, the same shipped.
    // Engine bulk-16 (37,895 and 28,714 before): bulk-16's declarations end with `item_scopes` (an item component's handler scopes, added to
    // v16 in place), which a mod with none writes as an empty list: one byte, the same
    // shipped.
    // Engine bulk-18 (37,896 and 28,715 before; batch Q2): a function's declaration carries
    // `callers` (`internal fn`), none for a `pub fn`: one byte each of the nova's five
    // declared functions, the same shipped.
    // D01 (defects-j, 37,901 and 28,720 before): on an engine that refuses a tick's
    // limits as `other("tick-limit")`, the nova's search (`world.all`) asks for one
    // past 4,096 and a `too-large` fails it in the new, longer words ("more than
    // 4,096 things found, or an area reaching past 256 m"): 45 bytes, the same
    // shipped.
    // Engine bulk-20 (37,946 and 28,765 before; batch U): the declarations end with
    // `component_catch_ups` (catchup-countdown E-C1), an empty list for a mod with none:
    // one byte, the same shipped.
    // base-logic 0.3.0 (perf-opt-1, batch W; 37,947 and 28,766 before): the owner's
    // item 683 makes `Freezable.thaw` required, so the puddle offers it: one more
    // offered function, exported and declared, 378 bytes, 339 shipped.
    // reach (O8, 2026-12-04; 38,325 and 29,105 before): `world` is the world the
    // code's entity is in, so the nova's world reads ask the engine's `space-of` once
    // (`patina.host.here.space`) for the entity its runs keep: 125 bytes, 101
    // shipped. Re-pinned under the owner's delegation.
    // r3/types (X3, X5; 38,450 and 29,206 before): the census reads `thing.position`,
    // a block thing's cell centre, so its things are wide (handle, offer, lasting
    // form) to tell a cell from an entity: 2,047 bytes, 1,670 shipped.
    // r3/types-fix (40,497 and 30,876 before): a wide thing's handle is the search's
    // for the tick, so its entity is found again by its lasting id
    // (`patina.var.entity.found`): 311 bytes, 212 shipped.
    // r7/predicted (P7, 2026-12-05; 40,808 and 31,088 before): a predicted entry keeps
    // the call's seed and a count of the run's draws in its state block, for `random`
    // there: 42 bytes, the same shipped. r8 (2026-12-05): only a mod whose code draws
    // keeps them (rung 12); the nova draws nothing, so the 42 are gone again.
    // r8/run-actor (B6, the owner's Q34 and Q35, 2026-12-05; 40,808 and 31,088
    // before): the nova calls other mods' things, so its press's run keeps its presser
    // (`player-of`), each call carries them (`calls.carry-player`), and the entry other
    // mods call takes the player they carry (`calls.run-player`): 1,281 bytes, 978
    // shipped.
    assert_eq!(
        (nova.component.len(), shipped(&nova)),
        (42_089, 32_066),
        "patina-nova"
    );
    // The belt likewise (31,034 and 23,484 before).
    // The belt from E13 as the nova: 31 bytes less, 39 shipped (27,129 and 19,837
    // before). From perf-opt-1 the optimiser folds its code: 24 bytes less in both
    // forms (27,098 and 19,798 before); then 8 less, as the nova (27,074 and 19,774
    // before).
    // From engine `8593242cec` (D07) the belt as the nova: one byte more, an empty
    // list of payload claims (27,098 and 19,798 before).
    // N06: the belt claims `due-tasks`, `host-events`, `task-pause` and `task-spawn`,
    // 196 bytes (27,099 and 19,799 before).
    // defects-c, 2026-11-19 (27,263 and 19,963 before): the allocator as the nova's
    // (D61), 196 bytes, 174 shipped; and 384, 359 shipped, for its paused calls:
    // an owner the engine refuses to find fails the run in its words (D50), and
    // each wait site names its function, which the engine names a resumed call by
    // (D54). Those two were measured together.
    // D09 (27,843 and 20,496 before): as the nova, every part a draft of 1, 120 bytes,
    // the same shipped.
    // perf/cost-items (27,963 and 20,616 before): the compare as the nova's (C04), 83.
    // Engine bulk-16 (28,046 and 20,699 before): the declarations' `item_scopes`, as
    // the nova's, one byte.
    // crossmod engine-backed (28,047 and 20,700 before): the conveyor's `emit thawed`
    // raises `Freezable.thawed` as the trait's event too, which a mod that offers the
    // trait without depending on the belt hears (the engine's E1): `raise-trait`'s
    // import and the function that calls it with its refusal, 727 bytes, 529 shipped.
    // Engine bulk-18 (28,774 and 21,229 before; batch Q2): `callers` in each of its four
    // functions' declarations, as the nova's, one byte each.
    // Engine bulk-20 (28,778 and 21,233 before; batch U): `component_catch_ups`, as the
    // nova's, one byte.
    // base-logic 0.3.0 (perf-opt-1, batch W; 28,779 and 21,234 before): the conveyor
    // and the crate offer the now required `Freezable.thaw`, the conveyor's `thaw_in`
    // calling it: 671 bytes, 591 shipped.
    // lang/traits (29,450 and 21,825 before; a trait's event carries its values,
    // 2026-12-04): the trait's raise takes the bytes of the event's values, none for
    // `thawed`: 10 bytes, the same shipped.
    assert_eq!(
        (belt.component.len(), shipped(&belt)),
        (29_460, 21_835),
        "patina-belt"
    );
    gate("patina-nova, shipped", shipped(&nova), 33_500);
    gate("patina-belt, shipped", shipped(&belt), 24_500);
    // defects-c, 2026-11-19: a reading the engine refuses fails the run in words
    // (D50), each reading saying what was refused and its error type's cases how;
    // and the allocator says why it failed (D61). Budget the measurement, held to a
    // tenth over it (1,637; 1,400 before).
    gate("patina-nova's words", part(&nova, "words"), 1_637);
    // lists-seams S6 (lang-core-2, batch U): a loop of trait calls on narrow things is
    // one `calls.call-each` (one host call for the loop, not one a thing), so the caster's
    // first trait call brings `patina.each.Freezable.freeze` (494 B) with its import and
    // glue: against the same caster with neither, core +1,418 -> +2,118 and component
    // +2,703 -> +3,813 at lists-seams' head; the batch 15 more (+2,133 / +3,828), against
    // bulk-20. Budget the measurement (3,081 shipped; 2,300 before), held to a tenth over it.
    // r8/run-actor (B6, the owner's Q34, 2026-12-05): a call through a `pub` trait may
    // reach another mod, so the caster's first one also keeps the run's player
    // (`player-of` in its press's run), carries it (`calls.carry-player`) and takes it
    // in the entry other mods call (`calls.run-player`): 3,463 shipped, budgeted as
    // measured (3,081 before).
    gate(
        "the caller's first trait call",
        shipped(&one) - shipped(&none),
        3_463,
    );
    gate(
        "a second trait function called",
        shipped(&two) - shipped(&one),
        250,
    );
    // Rung 15: the plain mod declares no system, so it exports no `plugin-systems`
    // and no longer pays for what that export shared with `plugin-calls`, which the
    // first offering component now brings (2,432 before, budget 2,300). Budget the
    // measurement, held to a tenth over it (2,864): re-set by the orchestrator,
    // 2026-11-18, attribution moved, no total grew.
    gate(
        "a first offering component",
        shipped(&offering) - shipped(&plain),
        2_604,
    );
    gate(
        "a second offering component",
        shipped(&both) - shipped(&beside),
        600,
    );
}

/// A budget set for the follow-up to rung 8 (the orchestrator's, from the
/// measurements of its stage 0, `docs/slice-8-costs.md`), held with a tenth of
/// slack.
fn gate(what: &str, measured: i64, budget: i64) {
    eprintln!("gate: {what}: {measured} (budget {budget})");
    assert!(
        measured * 10 <= budget * 11,
        "{what}: {measured} is over its budget of {budget} by more than a tenth"
    );
}

/// One more call of a kind, as (the name of the pair of components that make it
/// once and twice, what the caller declares, the loop it is in, the call).
const CALL_KINDS: [(&str, &str, &str, &str); 9] = [
    (
        "Static",
        "    needs puddle: Puddle\n",
        "if true",
        "puddle.freeze(2s)",
    ),
    (
        "Store",
        "",
        "for p in world.all(Puddle)",
        "p.Puddle.freeze(2s)",
    ),
    ("Read", "", "for p in world.all(Puddle)", "p.Puddle.peek()"),
    ("Empty", "", "for p in world.all(Puddle)", "p.Puddle.idle()"),
    (
        "StoreOne",
        "    var n = 0\n",
        "for p in world.all(Puddle)",
        "p.Puddle.freeze(2s)",
    ),
    (
        "StoreThree",
        "    needs side: Side\n    var n = 0\n    sync var m = 0\n",
        "for p in world.all(Puddle)",
        "p.Puddle.freeze(2s)",
    ),
    (
        "Back",
        "    var heard = 0\n    pub fn note() { heard += 1 }\n",
        "for p in world.all(Puddle)",
        "p.Puddle.strike#(entity)",
    ),
    (
        "Trait",
        "",
        "for thing in world.all(Freezable)",
        "thing.freeze(2s)",
    ),
    (
        "TraitRead",
        "",
        "for thing in world.all(Freezable)",
        "thing.is_frozen()",
    ),
];

/// The steps one call takes, by its kind and by the function they are spent in: a
/// handler that makes the call twice, less one that makes it once. The kinds: a
/// function of a needed component (a plain call); onto another entity's component
/// where the callee stores a var, only reads one, or does nothing (the glue alone);
/// the same store from a caller that holds one writable part, and three; a callee
/// that calls back onto the caller's entity; through a trait to the mod's own
/// thing and to another mod's; and the offerer's side of a call across mods.
#[test]
fn the_steps_of_a_call_by_its_kind() {
    let Some(backend) = backend() else { return };
    let base = base(&backend, FREEZABLE);
    let mut script = String::from(
        "component Puddle: Freezable {
    sync var iced = false
    pub fn freeze(duration: time) acts { iced = true }
    fn is_frozen() -> bool => iced
    pub fn peek() {
        let seen = iced
    }
    pub fn idle() { }
    pub fn strike1(by: Entity with Back1) { by.Back1.note() }
    pub fn strike2(by: Entity with Back2) { by.Back2.note() }
}
component Side {
    var a = 0
}
",
    );
    for (name, declares, open, call) in CALL_KINDS {
        for (n, times) in [("1", 1), ("2", 2)] {
            let call = call.replace('#', n);
            let body = format!("            {call}\n").repeat(times);
            script.push_str(&format!(
                "component {name}{n} {{\n{declares}    on use(by: Entity) {{\n        {open} {{\n{body}        }}\n    }}\n}}\n"
            ));
        }
    }
    let linked = link(
        &mut a_mod(&backend, &[("f.pta", &script)], &[base]),
        "frostcraft",
    );
    let decls = declared(&backend, &linked);
    let (puddle, belt) = (type_id("frostcraft:puddle"), type_id("beltworks:conveyor"));
    let is_frozen = method("base", "is_frozen");
    let host = |types: Vec<u64>| {
        let mut h = Scripted::new();
        h.server = true;
        // The caster carries every component; entity 51 is a puddle.
        fresh_as(&mut h, &decls, "frostcraft", CASTER.0);
        fresh_as(&mut h, &decls, "frostcraft", 51);
        // Entity 51 is the mod's own puddle; entity 31 another mod's conveyor.
        // `types` are the component types the declarations say offer the trait.
        finds(
            &mut h,
            vec![(51, 5100, puddle), (31, 3100, belt)],
            types,
            Default::default(),
        );
        h.on("manifold:interop/calls#call", move |cx, args| {
            // `is_frozen` answers a bool; `freeze` answers nothing.
            let answer: &[u8] = if args[3].i64() as u64 == is_frozen {
                &[0]
            } else {
                &[]
            };
            cx.list_at(args[6].i32() as u32, 0, 4, answer);
            Ok(vec![])
        });
        // A loop of `freeze` on things is one `call-each` [lists-seams S6].
        call_each_as_calls(&mut h, |_, _, _, _| {});
        h
    };
    type Profile = std::collections::BTreeMap<String, u64>;
    // One run of `component`'s handler: its steps, by function, and what it asked.
    let run_of = |component: &str, types: Vec<u64>| -> (Profile, Vec<String>) {
        let mut run = Run::new(&linked, host(types));
        run.m.profile = Some(Default::default());
        run.dispatch(component, "use", CASTER, (5, 50))
            .unwrap_or_else(|e| panic!("{component}: {e:?}"));
        let profile = run
            .m
            .profile
            .take()
            .unwrap()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        let asked = run.host().log.iter().map(|a| a.name.clone()).collect();
        (profile, asked)
    };
    // What a second call adds: steps by function, most first, and host calls.
    let one_more = |name: &str, types: Vec<u64>| -> (u64, String, String) {
        let (once, asked_once) = run_of(&format!("{name}1"), types.clone());
        let (twice, asked_twice) = run_of(&format!("{name}2"), types);
        // The two handlers are two components: a function named for the
        // component is the same function under either name.
        let plain = |f: &str, n: &str| f.replace(&format!("{name}{n}"), name);
        let mut by: std::collections::BTreeMap<String, i64> = Default::default();
        for (f, n) in &twice {
            *by.entry(plain(f, "2")).or_default() += *n as i64;
        }
        for (f, n) in &once {
            *by.entry(plain(f, "1")).or_default() -= *n as i64;
        }
        let total: i64 = by.values().sum();
        let mut by: Vec<(String, i64)> = by.into_iter().filter(|(_, n)| *n != 0).collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let total = total as u64;
        let mut hosts: std::collections::BTreeMap<String, i64> = Default::default();
        for a in &asked_twice {
            *hosts.entry(a.clone()).or_default() += 1;
        }
        for a in &asked_once {
            *hosts.entry(a.clone()).or_default() -= 1;
        }
        let hosts: Vec<String> = hosts
            .into_iter()
            .filter(|(_, n)| *n != 0)
            .map(|(a, n)| format!("{n} {}", a.rsplit('#').next().unwrap_or(&a)))
            .collect();
        let by: Vec<String> = by.iter().map(|(f, n)| format!("{f} {n}")).collect();
        (total, by.join(", "), hosts.join(", "))
    };
    eprintln!("== one more call, in steps ==");
    let mut steps = std::collections::BTreeMap::new();
    for (label, name, types) in [
        ("a function of a needed component", "Static", vec![]),
        (
            "onto another entity's component: stores a var",
            "Store",
            vec![],
        ),
        ("the same: only reads", "Read", vec![]),
        ("the same: an empty function", "Empty", vec![]),
        (
            "stores; the caller holds one writable part",
            "StoreOne",
            vec![],
        ),
        ("stores; the caller holds three", "StoreThree", vec![]),
        ("the callee calls back onto the caller", "Back", vec![]),
        (
            "through a trait, the mod's own thing: stores",
            "Trait",
            vec![puddle],
        ),
        (
            "through a trait, the mod's own thing: reads",
            "TraitRead",
            vec![puddle],
        ),
        (
            "through a trait, another mod's thing (the caller's side): stores",
            "Trait",
            vec![belt],
        ),
        (
            "through a trait, another mod's thing (the caller's side): reads",
            "TraitRead",
            vec![belt],
        ),
    ] {
        let (total, by, hosts) = one_more(name, types);
        eprintln!("{label}: {total} steps; host calls: {hosts}\n    {by}");
        steps.insert(label, total);
    }

    // The offerer's side of a call across mods: the host's call of the entry.
    let belt_mod = link(
        &mut a_mod(
            &backend,
            &[("crate.pta", CRATE)],
            &[self::base(&backend, FREEZABLE)],
        ),
        "belt",
    );
    for (entry, args) in [
        ("Crate.freeze", Bytes::default().float(5.0).done()),
        ("Crate.is_frozen", vec![]),
        ("Shelf.is_frozen", vec![]),
    ] {
        let mut run = Run::new(&belt_mod, host_with_thing(&backend, &belt_mod));
        run.m.profile = Some(Default::default());
        let before = run.m.fuel;
        offered(&mut run, entry, &args);
        let total = before - run.m.fuel;
        let mut by: Vec<(&str, u64)> = run.m.profile.take().unwrap().into_iter().collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let by: Vec<String> = by.iter().map(|(f, n)| format!("{f} {n}")).collect();
        let hosts: Vec<String> = run
            .host()
            .log
            .iter()
            .map(|a| a.name.rsplit('#').next().unwrap_or(&a.name).to_string())
            .collect();
        eprintln!(
            "the offerer's side, `{entry}`: {total} steps; host calls: {}\n    {}",
            hosts.join(", "),
            by.join(", ")
        );
    }
    let at = |label: &str| steps[label];
    assert!(
        at("a function of a needed component")
            < at("onto another entity's component: stores a var")
    );
}
