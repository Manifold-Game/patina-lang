//! base-lib-1, K1: a mod keys what it declares (its components and their parts, its
//! events, its amounts' kinds, its traits) in the namespace its `mod.toml` names, the
//! engine's `key_namespace()`: a base pack (`base-items`, `namespace = "base"`) keys
//! `base:coins` and `base:coin_purse`, as its data must be (the data stage refuses an
//! entry outside it) and as everything the base library ships is keyed (the owner's
//! L4). Its functions are still named by its id (`base-items::CoinPurse.deposit`): a
//! call is routed to a mod, and two mods may share a namespace. A dependent names a
//! namespaced dependency's things by that namespace too. A mod with no namespace keys
//! by its id, as before.

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_host::Value;
use patina_manifold::decls::type_id;
use patina_manifold::{Backend, Linked};
use patina_sema::Interface;
use review_backend_support::*;

/// The currency, as base-items would hold it.
const CASH: &str = "pub amount Coins

pub component CoinPurse {
    sync(owner) var balance: Coins = Coins.zero

    pub event changed

    pub fn earn(amount: int, from: string) {
        deposit(Coins.mint(amount, reason: from))
    }

    pub fn deposit(coins: Coins) {
        balance.merge(coins)
        emit changed
    }
}
";

/// What hears the purse's event, in the purse's own mod.
const LEDGER: &str = "component Ledger {
    needs purse: CoinPurse
    var entries = 0
    on purse.changed { entries += 1 }
}
";

const FREEZABLE: &str = "pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => false
    event thawed()
}
";

const CRATE: &str = "component Crate: Freezable {
    sync var cold = false
    fn freeze(duration: time) acts { cold = true }
    fn is_frozen() -> bool => cold
}
";

/// The mod `id` (in `namespace`, if any) of `files`, against `deps`.
fn a_mod(
    backend: &Arc<Backend>,
    namespace: Option<&str>,
    files: &[(&str, &str)],
    deps: &[Interface],
) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    db.set_verify(true);
    db.set_assets(assets());
    db.set_namespace(namespace.map(str::to_string));
    for (path, text) in files {
        db.set_file(&format!("scripts/{path}"), text.to_string());
    }
    db.set_interfaces(deps.to_vec());
    db
}

fn link(db: &mut Db, id: &str) -> Linked {
    linked(db.build(id, &Default::default()))
}

/// Each trait the mod declares, uses or offers: its key, and its role.
fn traits(backend: &Backend, l: &Linked) -> Vec<(String, String)> {
    let decls = declared(backend, l);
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
            (text(at(t, "key")).to_string(), role)
        })
        .collect()
}

/// Each offer: (component type id, method id, the function's name).
fn offers(backend: &Backend, l: &Linked) -> Vec<(u64, u64, String)> {
    let decls = declared(backend, l);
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
                .expect("an offered function is declared");
            (uint(at(o, "component")), uint(at(o, "method")), name)
        })
        .collect()
}

/// A base pack's amount's kind is generated in its namespace, named by its own
/// catalog; the same mod with no namespace keys it by its id, as before.
#[test]
fn an_amounts_kind_is_keyed_in_the_mods_namespace() {
    let Some(backend) = backend() else { return };
    let based = link(
        &mut a_mod(
            &backend,
            Some("base"),
            &[("cash.pta", CASH), ("ledger.pta", LEDGER)],
            &[],
        ),
        "base-items",
    );
    assert_eq!(based.data_files.len(), 1);
    assert!(
        based.data_files[0]
            .1
            .contains("AmountKind(id: \"base:coins\", name: \"base-items.amount.coins\")"),
        "{}",
        based.data_files[0].1
    );
    let own = link(
        &mut a_mod(&backend, None, &[("cash.pta", CASH)], &[]),
        "cash",
    );
    assert!(
        own.data_files[0]
            .1
            .contains("AmountKind(id: \"cash:coins\", name: \"cash.amount.coins\")")
    );
    // Its balance holds the namespace's amount, and the event its ledger hears is
    // keyed in the namespace too; nothing is keyed `base-items:<name>` (its functions
    // are `base-items::<Component>.<fn>`).
    let decls = declared(&backend, &based);
    let text_of = format!("{decls:?}");
    assert!(text_of.contains("Str(\"base:coins\")"), "{text_of}");
    assert!(text_of.contains("base:coin_purse.changed"), "{text_of}");
    assert!(
        !text_of.contains("\"base-items:c") && !text_of.contains("\"base-items:l"),
        "{text_of}"
    );
}

/// A trait is keyed by the namespace of the mod declaring it, and so are its
/// functions' ids: `base::Freezable` whichever base pack holds it. An offerer in the
/// namespace offers its component under the namespace's key and names its functions
/// by its id; an offerer with no namespace keys its component by its id.
#[test]
fn a_trait_and_its_offers_are_keyed_by_namespace() {
    let Some(backend) = backend() else { return };
    let logic =
        a_mod(&backend, Some("base"), &[("freezable.pta", FREEZABLE)], &[]).interface("base-logic");
    assert_eq!(logic.namespace.as_deref(), Some("base"));
    // A base pack offering it.
    let l = link(
        &mut a_mod(
            &backend,
            Some("base"),
            &[("crate.pta", CRATE)],
            std::slice::from_ref(&logic),
        ),
        "base-belt",
    );
    let krate = type_id("base:crate");
    assert_eq!(
        traits(&backend, &l),
        [("base::Freezable".to_string(), format!("Offers {krate:#x}"))]
    );
    let mut got = offers(&backend, &l);
    got.sort();
    let mut want = vec![
        (
            krate,
            type_id("base::Freezable::freeze"),
            "base-belt::Crate.freeze".to_string(),
        ),
        (
            krate,
            type_id("base::Freezable::is_frozen"),
            "base-belt::Crate.is_frozen".to_string(),
        ),
    ];
    want.sort();
    assert_eq!(got, want);
    // A mod with no namespace offering it: the trait's key is the same.
    let l = link(
        &mut a_mod(&backend, None, &[("crate.pta", CRATE)], &[logic]),
        "belt",
    );
    let krate = type_id("belt:crate");
    assert_eq!(
        traits(&backend, &l),
        [("base::Freezable".to_string(), format!("Offers {krate:#x}"))]
    );
    assert!(offers(&backend, &l).iter().all(|(c, m, _)| *c == krate
        && (*m == type_id("base::Freezable::freeze")
            || *m == type_id("base::Freezable::is_frozen"))));
}

/// A dependent of a namespaced mod calls its purse by the purse's namespaced type and
/// the function's id by the mod's id, and mints its currency under the namespace's
/// key.
#[test]
fn a_dependent_names_a_namespaced_dependencys_things_by_its_namespace() {
    use patina_interp::scripted::Scripted;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let cash = a_mod(&backend, Some("base"), &[("cash.pta", CASH)], &[]).interface("base-items");
    let payer = "component Payer {
    on use(user: Entity) {
        if let p: Entity with CoinPurse = user {
            p.CoinPurse.earn(3, from: \"quest reward\")
        }
    }
}
";
    let mut db = a_mod(&backend, None, &[("payer.pta", payer)], &[cash]);
    let caller = link(&mut db, MOD);
    let decls = declared(&backend, &caller);
    let types = patina_wasm::abi::Types::new(&backend.resolve);
    let calls = format!("manifold:interop/calls@{}", backend.resolved.version);
    let (call_po, _, _) = types
        .result_payload(&types.result_of(&calls, "call").unwrap())
        .unwrap();
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("payer")), default_of(&decls, "payer"));
    let purse = type_id("base:coin_purse");
    h.parts.insert((4, purse), Vec::new());
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        c.borrow_mut()
            .push((args[2].i64() as u64, args[3].i64() as u64));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + call_po, 0);
        cx.u32(rp + call_po + 4, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Payer", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        called.borrow().as_slice(),
        [(
            purse,
            patina_manifold::xcalls::function_id("base-items::CoinPurse.earn")
        )]
    );
}

/// A base pack's code waiting for its own event (I4c) pauses on the event as its
/// `emit` raises it, keyed in the namespace (`base:door.opened`), and reads it with
/// that key's decoder: keyed by the mod's id (`base-logic:…`) the wait would never
/// wake.
#[test]
fn a_wait_for_the_mods_own_event_is_keyed_in_its_namespace() {
    let Some(backend) = backend() else { return };
    const DOOR: &str = "component Door {
    event opened
    event ticked(n: int)
    on use(other) {
        emit opened
        emit ticked(n: 1)
    }
}

component Watcher {
    needs door: Door
    sync var seen = 0

    fn of_need() {
        wait door.opened
        seen += 1
    }
}

component Bell {
    needs door: Door
    sync var rang = 0
    on door.opened { rang += 1 }
}
";
    let based = link(
        &mut a_mod(&backend, Some("base"), &[("door.pta", DOOR)], &[]),
        "base-logic",
    );
    let key = |name: &str| patina_host::fnv1a(name.as_bytes(), patina_host::FNV_OFFSET) as i64;
    let body = format!(
        "{:?}",
        based
            .pir
            .functions
            .iter()
            .find(|f| f.name == "Watcher.of_need")
            .expect("the waiting function")
            .body
    );
    assert!(
        body.contains(&format!("I64({})", key("base:door.opened"))),
        "pauses on the namespace's key"
    );
    assert!(!body.contains(&format!("I64({})", key("base-logic:door.opened"))));
    let has = |n: &str| based.pir.functions.iter().any(|f| f.name == n);
    assert!(has("patina.event.take.base:door.opened"));
    // What a handler hears of the door is keyed the same way.
    let decls = format!("{:?}", declared(&backend, &based));
    assert!(decls.contains("base:door.opened"), "{decls}");
}
