//! Rung 8 (the freeze spell), the backend: what a mod whose components offer a trait
//! declares to the engine, and what the engine's call of an offered function does,
//! run in the interpreter against a scripted host (`review_backend_support`).
//!
//! A function a `pub` trait promises is reachable by any mod through the host's
//! offer table; a trait that is not `pub` never reaches it.

mod review_backend_support;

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
    fn freeze(duration: time)
    fn is_frozen() -> bool => false
    event thawed()
}
";

/// The mod `id` of `files`, against its dependencies' surfaces: a database, kept
/// for its own surface.
fn a_mod(backend: &Arc<Backend>, files: &[(&str, &str)], deps: &[Interface]) -> Db {
    let mut db = Db::new(Arc::clone(backend));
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
    fn freeze(duration: time) {
        cold = true
        if duration > 2s { chills += 10 } else { chills += 1 }
    }
    fn is_frozen() -> bool => cold
}
component Shelf: Freezable {
    var n = 0
    fn freeze(duration: time) { n += 1 }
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

fn method(owner: &str, name: &str) -> u64 {
    type_id(&format!("{owner}::Freezable::{name}"))
}

/// An offerer declares, for each component and trait: every function the trait
/// promises under the trait function's own id (the default it left out too), and
/// the two hidden offers. Each offer names a function the mod declares, with what
/// it reads and writes and a signature.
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
    assert_eq!(
        of(krate),
        [
            "belt::#offers",
            "belt::Crate.#offers Freezable",
            "belt::Crate.freeze",
            "belt::Crate.is_frozen",
        ]
    );
    assert_eq!(
        of(shelf),
        [
            "belt::#offers",
            "belt::Shelf.#offers Freezable",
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
    // The hidden ones are the same for both components, and neither is a
    // function's id.
    assert_eq!(id_of(krate, "belt::#offers"), id_of(shelf, "belt::#offers"));
    assert_ne!(id_of(krate, "belt::#offers"), method("base", "freeze"));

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

/// The `#is` id of each offering component, by the component's type id.
fn is_ids(backend: &Backend, linked: &Linked, mod_id: &str) -> Vec<(u64, u64)> {
    offers(backend, linked)
        .into_iter()
        .filter(|(_, _, name)| *name == format!("{mod_id}::#offers"))
        .map(|(c, m, _)| (c, m))
        .collect()
}

fn any_ids(backend: &Backend, linked: &Linked) -> Vec<u64> {
    offers(backend, linked)
        .into_iter()
        .filter(|(_, _, name)| name.contains(".#offers "))
        .map(|(_, m, _)| m)
        .collect()
}

/// A trait's shape is part of what "offers it" means: the structure of every type
/// its functions take and give, all the way down. A case added to an enum, a
/// field added to a struct, a changed type: each is another `#is`, so a mod built
/// against the old shape is not found by one built against the new. What does not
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
        (
            is_ids(&backend, &linked, "belt")[0].1,
            any_ids(&backend, &linked)[0],
        )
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
    // Who the offerer is, for telling a creator of a mismatch by name.
    let said = String::from_utf8(offered(&mut run, "key.Crate.Freezable", &[])).unwrap();
    assert_eq!(
        said,
        "belt:crate\nfn freeze(time)->nothing;fn is_frozen()->bool;event thawed;"
    );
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
    fn poke(n: int, flag: bool, name: string, at: Vec3, mood: Mood, who: Entity, tally: Tally) -> Tally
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
    fn poke(n: int, flag: bool, name: string, at: Vec3, mood: Mood, who: Entity, tally: Tally) -> Tally {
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
/// the Cooldown stand-in, and the base library's surface.
fn nova(backend: &Arc<Backend>) -> Linked {
    let base = base(backend, &read(&format!("{FOLDER}/base__freezable.pta")));
    let mut db = a_mod(
        backend,
        &[
            ("frost_nova.pta", &read(&format!("{FOLDER}/frost_nova.pta"))),
            (
                "cooldown.pta",
                &read("tests/mods/patina-frost/scripts/cooldown.pta"),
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

/// A host for the nova's handler: the caster stands at the origin, the recharge is
/// ready, and the world holds what `offering` says: for each component type that
/// offers, its entities with where they are.
fn nova_host(offering: Offering, called: std::rc::Rc<std::cell::RefCell<Vec<Called>>>) -> Scripted {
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
    let types: Vec<u64> = offering.iter().map(|(t, _)| *t).collect();
    h.on("manifold:interop/calls#offers", move |cx, args| {
        assert_eq!(args[0].i64() as u64, {
            // The trait's `#is`: its mod, its name and its whole shape.
            type_id(
                "base::Freezable::#is(fn freeze(time)->nothing;fn is_frozen()->bool;event thawed;)",
            )
        });
        let rp = args[1].i32() as u32;
        let bytes: Vec<u8> = types.iter().flat_map(|t| t.to_le_bytes()).collect();
        let at = cx.alloc(&bytes);
        cx.u32(rp, at);
        cx.u32(rp + 4, types.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#query-in", move |cx, args| {
        // The arguments are in memory: the filter's `with` names one component.
        let (at, rp) = (args[0].i32() as u32, args[1].i32() as u32);
        let word = |cx: &patina_interp::scripted::Cx<'_>, a: u32| {
            u32::from_le_bytes(cx.mem.read(a, 4).unwrap().try_into().unwrap())
        };
        // Find the `with` list: the only (pointer, 1) pair whose target is one of
        // the offering types.
        let mut component = None;
        for off in (0..160).step_by(4) {
            let (p, n) = (word(cx, at + off), word(cx, at + off + 4));
            if n == 1
                && let Ok(b) = cx.mem.read(p, 8)
            {
                let id = u64::from_le_bytes(b.try_into().unwrap());
                if offering.iter().any(|(t, _)| *t == id) {
                    component = Some(id);
                    break;
                }
            }
        }
        let component = component.expect("a component to look for");
        let found = &offering.iter().find(|(t, _)| *t == component).unwrap().1;
        cx.list_at(rp, 0, 4, &rows(found));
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
    // One question of who offers, one search for each type that does.
    assert_eq!(run.host().asked("manifold:interop/calls#offers").len(), 1);
    assert_eq!(run.host().asked("manifold:entity/entity#query-in").len(), 2);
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

/// With nothing that offers, the nova finds nothing and nothing fails; what the
/// host refuses of a call fails the run at the call, with its reason.
#[test]
fn nothing_offered_is_nothing_found_and_a_refused_call_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = nova(&backend);
    let called: std::rc::Rc<std::cell::RefCell<Vec<Called>>> = Default::default();
    let mut run = Run::new(&linked, nova_host(vec![], std::rc::Rc::clone(&called)));
    run.dispatch("FrostNova", &format!("on.{NOVA_EVENT}"), CASTER, (0, 0))
        .unwrap();
    assert!(called.borrow().is_empty());
    assert!(
        run.host()
            .asked("manifold:entity/entity#query-in")
            .is_empty()
    );

    let belt = type_id("beltworks:conveyor");
    let mut h = nova_host(
        vec![(belt, vec![(31, 3100, [2.0, 64.0, 0.0])])],
        std::rc::Rc::clone(&called),
    );
    // call-error::unavailable(text).
    h.on("manifold:interop/calls#call", |cx, args| {
        let rp = args[6].i32() as u32;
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
    pub fn freeze(duration: time) { iced = true }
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
        h.on("manifold:interop/calls#offers", move |cx, args| {
            let rp = args[1].i32() as u32;
            let bytes: Vec<u8> = types.iter().flat_map(|t| t.to_le_bytes()).collect();
            let at = cx.alloc(&bytes);
            cx.u32(rp, at);
            cx.u32(rp + 4, types.len() as u32);
            Ok(vec![])
        });
        // Every entity carrying a component: its handles, then their rows.
        h.on("manifold:entity/entity#all", |cx, args| {
            let wanted = u64::from_le_bytes(
                cx.mem
                    .read(args[3].i32() as u32, 8)
                    .unwrap()
                    .try_into()
                    .unwrap(),
            );
            let handle: u64 = if wanted == type_id("frostcraft:puddle") {
                51
            } else {
                31
            };
            cx.list_at(args[6].i32() as u32, 0, 4, &handle.to_le_bytes());
            Ok(vec![])
        });
        h.on("manifold:entity/entity#read-entities", |cx, args| {
            let handle = u64::from_le_bytes(
                cx.mem
                    .read(args[0].i32() as u32, 8)
                    .unwrap()
                    .try_into()
                    .unwrap(),
            );
            // No pose asked for: a row is its header.
            let mut out = Vec::new();
            out.extend_from_slice(&1u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&handle.to_le_bytes());
            out.extend_from_slice(&(handle * 100).to_le_bytes());
            out.extend_from_slice(&0u64.to_le_bytes());
            cx.list_at(args[3].i32() as u32, 0, 4, &out);
            Ok(vec![])
        });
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
    let mut run = Run::new(&linked, host(&called, vec![]));
    run.dispatch("Caster", "use", CASTER, (5, 50)).unwrap();
    assert!(called.borrow().is_empty());
    assert!(run.host().asked("manifold:interop/calls#offers").is_empty());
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
                &read("tests/mods/patina-frost/scripts/cooldown.pta"),
            ),
            (
                "effects.pta",
                &read("tests/mods/patina-frost/scripts/effects.pta"),
            ),
        ],
        &[],
    );
    let linked = link(&mut db, "game");
    assert!(linked.pir.function("patina.host.find_player").is_some());
}
