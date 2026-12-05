//! Rung 13: calls between mods by component [X4]. A dependency's `pub` component's
//! `pub fn`, called on another entity, with a dependency's amount minted by grant
//! and handed over: what the checker says, and what each side declares to the
//! host. Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use review_backend_support::*;

/// The currency's mod: its amount, and a purse other mods deposit into.
const CASH: &str = "pub amount Gold

pub component CoinPurse {
    sync(owner) var balance: Gold = Gold.zero

    pub fn deposit(coins: Gold) {
        balance.merge(coins)
    }

    pub fn withdraw(amount: int) -> Gold fails AmountError {
        let taken = try balance.split(amount)
        return taken
    }

    var tips = 0
    pub fn tip(n: int) { tips += n }
    pub fn thank(n: int) { tips += 2 * n }
}
";

/// A mod that pays a player from its own mint of the currency.
const PAYER: &str = "component Payer {
    on use(user: Player) {
        if let p: Player with CoinPurse = user {
            p.CoinPurse.deposit(Gold.mint(3, reason: \"quest reward\"))
        }
    }
}
";

fn cash(backend: &Arc<Backend>) -> (Db, patina_sema::Interface) {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/cash.pta", CASH.to_string());
    let b = db.build("cash", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the currency builds: {errors:#?}");
    let surface = db.interface("cash");
    (db, surface)
}

fn payer(backend: &Arc<Backend>, text: &str, uses: &[&str]) -> patina_db::Build {
    let (_, surface) = cash(backend);
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_uses(uses.iter().map(|u| u.to_string()).collect());
    db.set_file("scripts/payer.pta", text.to_string());
    db.set_interfaces(vec![surface]);
    db.build(MOD, &Default::default())
}

fn errors(b: &patina_db::Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

#[test]
fn the_surface_carries_the_amount_and_the_purse() {
    let Some(backend) = backend() else { return };
    let (_, surface) = cash(&backend);
    assert!(surface.text.contains("pub amount Gold"), "{}", surface.text);
    assert!(
        surface.text.contains("pub fn deposit(coins: Gold)"),
        "{}",
        surface.text
    );
}

#[test]
fn a_dependents_call_checks_and_builds() {
    let Some(backend) = backend() else { return };
    let b = payer(&backend, PAYER, &["item.mint-granted"]);
    assert_eq!(errors(&b), []);
    assert!(b.linked.is_some());
}

#[test]
fn minting_a_dependencys_amount_asks_for_the_grant() {
    let Some(backend) = backend() else { return };
    let b = payer(&backend, PAYER, &[]);
    assert_eq!(
        errors(&b),
        [(
            "P0472",
            "`Gold` is `cash`'s: minting it takes `item.mint-granted` under `[permissions] uses` in mod.toml"
                .to_string()
        )]
    );
}

#[test]
fn what_is_handed_over_is_gone() {
    let Some(backend) = backend() else { return };
    let b = payer(
        &backend,
        "component Payer {
    on use(user: Player with CoinPurse) {
        let coins = Gold.mint(3, reason: \"quest reward\")
        user.CoinPurse.deposit(coins)
        user.CoinPurse.deposit(coins)
    }
}
",
        &["item.mint-granted"],
    );
    let found = errors(&b);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.contains("coins"), "{found:?}");
}

/// A dependency's function that can fail is called from another mod [crossmod-1 F,
/// K2h]: a failure is the host's `failed`, with the error's bytes, and the host
/// undoes that call alone; a success is its result's bytes. On the scripted host: a
/// refusal (`not_enough`) takes the `??` way out and deposits nothing (the caller's
/// `tried` stays); a success hands the coins on to `deposit`.
#[test]
fn a_dependencys_function_that_can_fail_is_called_and_its_failure_handled() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let b = payer(
        &backend,
        "component Payer {
    var tried = 0
    var taken = 0
    on use(user: Entity) {
        if let p: Entity with CoinPurse = user {
            tried += 1
            let g = p.CoinPurse.withdraw(2) ?? return
            taken += 1
            p.CoinPurse.deposit(g)
        }
    }
}
",
        &[],
    );
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let caller = b.linked.expect("the payer links");
    let decls = declared(&backend, &caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, call_err) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    // A failure is the host's `failed`, with the error's bytes: the host undoes
    // that call alone [crossmod-1].
    let call_err = call_err.unwrap();
    let failed_case = t.case(&call_err, "failed").unwrap();
    let failed_at = call_po + t.variant_payload(&call_err).unwrap();
    let withdraw = patina_manifold::xcalls::function_id("cash::CoinPurse.withdraw");
    let deposit = patina_manifold::xcalls::function_id("cash::CoinPurse.deposit");
    let run = |answer: Result<Vec<u8>, Vec<u8>>| {
        let called = Rc::new(RefCell::new(Vec::new()));
        let mut h = Scripted::new();
        h.parts
            .insert((2, part("payer")), default_of(&decls, "payer"));
        h.parts.insert(
            (
                4,
                patina_manifold::xcalls::component_type("cash", "CoinPurse"),
            ),
            Vec::new(),
        );
        let c = Rc::clone(&called);
        h.on("manifold:interop/calls#call", move |cx, args| {
            let function = args[3].i64() as u64;
            let sent = cx.bytes(args[4], args[5]);
            c.borrow_mut().push((function, sent));
            let reply = if function == withdraw {
                answer.clone()
            } else {
                Ok(vec![])
            };
            let rp = args[args.len() - 1].i32() as u32;
            match reply {
                Ok(bytes) => {
                    let at = cx.alloc(&bytes);
                    cx.u8(rp, 0);
                    cx.u32(rp + call_po, at);
                    cx.u32(rp + call_po + 4, bytes.len() as u32);
                }
                Err(bytes) => {
                    let at = cx.alloc(&bytes);
                    cx.u8(rp, 1);
                    cx.u8(rp + call_po, failed_case as u8);
                    cx.u32(rp + failed_at, at);
                    cx.u32(rp + failed_at + 4, bytes.len() as u32);
                }
            }
            Ok(vec![])
        });
        // The caller opens a nested run for the call, and folds or undoes it.
        h.on("manifold:core/journal#begin", |_, _| {
            Ok(vec![patina_interp::Val::I32(1)])
        });
        for import in [
            "manifold:core/journal#commit",
            "manifold:core/journal#rollback",
        ] {
            h.on(import, |_, _| Ok(vec![patina_interp::Val::I32(1)]));
        }
        let mut run = Run::new(&caller, h);
        run.dispatch("Payer", "use", (2, 20), (4, 40)).unwrap();
        let payer = run.host().parts[&(2, part("payer"))].clone();
        (called.borrow().clone(), payer)
    };
    // Refused: `failed`, the error's case `not_enough` (0); no deposit; the way
    // out taken.
    let (called, payer) = run(Err(vec![0]));
    assert_eq!(
        called,
        [(withdraw, vec![4])],
        "withdraw 2, and nothing else"
    );
    assert_eq!(payer, vec![2, 0], "tried once, nothing taken");
    // Taken: the coins' held handle, 9, as its success's bytes.
    let (called, payer) = run(Ok(vec![9]));
    assert_eq!(called, [(withdraw, vec![4]), (deposit, vec![9])]);
    assert_eq!(payer, vec![2, 2], "tried and taken");
}

/// A component may need a dependency's (K2a, base-lib-1; once P0223), but another
/// mod's component is never added by this one (dec:1787).
#[test]
fn a_dependencys_component_is_needed_but_not_added() {
    let Some(backend) = backend() else { return };
    let b = payer(
        &backend,
        "component Payer {\n    needs purse: CoinPurse\n}\n",
        &[],
    );
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let b = payer(
        &backend,
        "component Payer {\n    on use(user: Entity) {\n        user.add(CoinPurse)\n    }\n}\n",
        &[],
    );
    assert!(!errors(&b).is_empty());
}

/// The function each side names: the caller's use of it is the callee's offer of
/// it, by id, name and signature.
#[test]
fn caller_and_callee_agree_on_the_function() {
    let Some(backend) = backend() else { return };
    let (mut db, _) = cash(&backend);
    let callee = db
        .build("cash", &Default::default())
        .linked
        .expect("it links");
    let offered = declared(&backend, &callee);
    let functions = items(at(&offered, "calls.functions"));
    let deposit = functions
        .iter()
        .find(|f| text(at(f, "name")) == "cash::CoinPurse.deposit")
        .unwrap_or_else(|| panic!("the purse offers deposit: {functions:?}"));
    // A function that can fail is offered too, its failure answered as its error's
    // bytes [crossmod-1]; its signature names what it fails with.
    let withdraw = functions
        .iter()
        .find(|f| text(at(f, "name")) == "cash::CoinPurse.withdraw")
        .unwrap_or_else(|| panic!("the purse offers withdraw: {functions:?}"));
    assert_ne!(
        uint(at(withdraw, "signature")),
        uint(at(deposit, "signature"))
    );
    let caller = linked(payer(&backend, PAYER, &["item.mint-granted"]));
    let declared_by_caller = declared(&backend, &caller);
    let uses = items(at(&declared_by_caller, "calls.uses"));
    assert_eq!(uses.len(), 1, "{uses:?}");
    assert_eq!(text(at(&uses[0], "name")), "cash::CoinPurse.deposit");
    assert_eq!(uint(at(&uses[0], "function")), uint(at(deposit, "id")));
    assert_eq!(
        uint(at(&uses[0], "signature")),
        uint(at(deposit, "signature"))
    );
    // Each of its systems may call it.
    for s in items(at(&declared_by_caller, "calls.systems")) {
        assert!(
            format!("{:?}", at(s, "calls")).contains("Function"),
            "{s:?}"
        );
    }
}

/// A mod with no call between mods declares no call: nothing of this costs it.
#[test]
fn a_mod_with_no_call_between_mods_declares_none() {
    let Some(backend) = backend() else { return };
    let b = payer(
        &backend,
        "component Payer {\n    var n = 0\n    on use(user: Player) { n += 1 }\n}\n",
        &[],
    );
    let declared = declared(&backend, &linked(b));
    assert!(
        matches!(at(&declared, "calls"), patina_host::Value::Option(None)),
        "{:?}",
        at(&declared, "calls")
    );
}

/// The caller's code, run against a scripted host: an entity carrying the purse
/// gets the minted coins through `calls.call` on its component, by the function's
/// id, the held value's handle in the bytes.
#[test]
fn the_call_goes_through_the_host_by_component() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let caller = linked(payer(
        &backend,
        "component Payer {
    on use(user: Entity) {
        if let p: Entity with CoinPurse = user {
            p.CoinPurse.deposit(Gold.mint(3, reason: \"quest reward\"))
        }
    }
}
",
        &["item.mint-granted"],
    ));
    let decls = declared(&backend, &caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let amounts = format!("manifold:item/amounts@{v}");
    let (mint_po, _, _) = t
        .result_payload(&t.result_of(&amounts, "mint").unwrap())
        .unwrap();
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let component_case = t
        .case(&t.param_of(&calls, "call", "target").unwrap(), "component")
        .unwrap();
    let minted = Rc::new(RefCell::new(Vec::new()));
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    // The payer on entity 2; the purse (cash's) on entity 4.
    h.parts
        .insert((2, part("payer")), default_of(&decls, "payer"));
    let purse = patina_manifold::xcalls::component_type("cash", "CoinPurse");
    h.parts.insert((4, purse), Vec::new());
    let m = Rc::clone(&minted);
    h.on("manifold:item/amounts#mint", move |cx, args| {
        m.borrow_mut().push((
            cx.text(args[0], args[1]),
            args[2].i64(),
            cx.text(args[3], args[4]),
        ));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + mint_po, 7);
        Ok(vec![])
    });
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        c.borrow_mut().push((
            args[0].i32(),
            args[1].i64() as u64,
            args[2].i64() as u64,
            args[3].i64() as u64,
            cx.bytes(args[4], args[5]),
        ));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + call_po, 0);
        cx.u32(rp + call_po + 4, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Payer", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        minted.borrow().as_slice(),
        [("cash:gold".to_string(), 3, "quest reward".to_string())]
    );
    assert_eq!(
        called.borrow().as_slice(),
        [(
            component_case as i32,
            4,
            purse,
            patina_manifold::xcalls::function_id("cash::CoinPurse.deposit"),
            vec![7]
        )]
    );
    // An entity without the purse is not paid: nothing minted, nothing called.
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("payer")), default_of(&decls, "payer"));
    h.on("manifold:item/amounts#mint", |_, _| {
        panic!("nothing is minted")
    });
    h.on("manifold:interop/calls#call", |_, _| {
        panic!("nothing is called")
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Payer", "use", (2, 20), (5, 50)).unwrap();
}

/// The callee's entry, as the host runs it for a dependent's call: the held value
/// in the call's bytes is the one its function merges into the purse.
#[test]
fn the_callee_takes_the_held_value_from_the_bytes() {
    use patina_interp::Val;
    use patina_interp::scripted::Scripted;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let (mut db, _) = cash(&backend);
    let callee = db
        .build("cash", &Default::default())
        .linked
        .expect("it links");
    let decls = declared(&backend, &callee);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    let manifest = &items(at(&decls, "server"))[0];
    for c in items(at(manifest, "components")) {
        let id = text(at(c, "local_id")).to_string();
        h.parts.insert(
            (4, patina_manifold::decls::type_id(&format!("cash:{id}"))),
            default_of(&decls, &id),
        );
    }
    let a = Rc::clone(&asked);
    h.on("manifold:entity/entity#ref-of", move |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, 4);
        cx.u64(rp + 24, 40);
        Ok(vec![])
    });
    for import in ["manifold:item/amounts#put", "manifold:item/amounts#merge"] {
        let a = Rc::clone(&a);
        h.on(import, move |cx, args| {
            a.borrow_mut().push((
                import,
                args.iter().map(|v| format!("{v:?}")).collect::<Vec<_>>(),
            ));
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 0);
            Ok(vec![])
        });
    }
    let mut run = Run::new(&callee, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 8);
    run.m.mem.write(AT, &[7]).unwrap();
    run.call(
        "patina.offer.CoinPurse.deposit",
        &[Val::I32(1), Val::I64(4), Val::I32(AT as i32), Val::I32(1)],
    )
    .unwrap();
    let asked = asked.borrow();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].1.iter().any(|v| v == "I32(7)"),
        "the held value 7 is put: {asked:?}"
    );
}

/// A built mod's shipped bytes: its component without the two names sections, as
/// rung 8's costs are measured (`freeze_backend.rs`).
fn shipped(linked: &patina_manifold::Linked) -> i64 {
    use wasmparser::{Parser, Payload};
    let mut names = 0;
    for p in Parser::new(0).parse_all(&linked.core) {
        if let Payload::CustomSection(c) = p.unwrap()
            && c.name() == "name"
        {
            names += c.range().len();
        }
    }
    let mut depth = 0u32;
    for p in Parser::new(0).parse_all(&linked.component) {
        match p.unwrap() {
            Payload::Version { .. } => depth += 1,
            Payload::End(_) => depth -= 1,
            Payload::CustomSection(c) if depth == 1 && c.name() == "component-name" => {
                names += c.range().len()
            }
            _ => {}
        }
    }
    (linked.component.len() - names) as i64
}

/// What a call between mods by component costs in bytes, beside rung 8's call
/// through a trait (its first 2,300, a second function 250): the caller's first
/// call and a second function called, and the callee's offer of its `pub fn`s.
/// Gated at the measurement and a tenth (the orchestrator's rule, 2026-11-17).
#[test]
fn what_a_call_between_mods_costs_in_bytes() {
    let Some(backend) = backend() else { return };
    let payer_with = |body: &str| {
        linked(payer(
            &backend,
            &format!(
                "component Payer {{\n    var n = 0\n    on use(user: Entity with CoinPurse) {{\n        n += 1\n{body}    }}\n}}\n"
            ),
            &[],
        ))
    };
    let none = shipped(&payer_with(""));
    let one = shipped(&payer_with("        user.CoinPurse.tip(1)\n"));
    let two = shipped(&payer_with(
        "        user.CoinPurse.tip(1)\n        user.CoinPurse.thank(1)\n",
    ));
    // The three that crossed when this was measured (deposit, tip, thank): since
    // K2h (base-lib-3) `withdraw` is offered too, so the purse is measured without
    // it, like for like.
    let three = CASH.replace(
        "    pub fn withdraw(amount: int) -> Gold fails AmountError {
        let taken = try balance.split(amount)
        return taken
    }
",
        "",
    );
    assert_ne!(three, CASH);
    let offering = {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file("scripts/cash.pta", three.clone());
        shipped(
            &db.build("cash", &Default::default())
                .linked
                .expect("it links"),
        )
    };
    let plain = {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file(
            "scripts/cash.pta",
            three.replace("pub component CoinPurse", "component CoinPurse"),
        );
        shipped(
            &db.build("cash", &Default::default())
                .linked
                .expect("it links"),
        )
    };
    let first = one - none;
    let second = two - one;
    let offer = offering - plain;
    eprintln!("bytes: the caller's first call between mods {first} (a trait's 2,300)");
    eprintln!("bytes: a second function called {second} (a trait's 250)");
    eprintln!("bytes: a component's `pub fn`s offered (deposit, tip, thank) {offer}");
    assert!(
        first > 0 && second > 0 && second <= first,
        "{first} then {second}"
    );
    // Measured 1,110, 186 and 2,716 (2026-11-17, engine 13a6cd5f48).
    for (what, measured, gate) in [
        // The r8 integration (2026-12-05): 1,366 measured, 905 at c66b1064 plus
        // r8/run-actor's 271 (the use keeps its player, `player-of`, and the call
        // carries them, `calls.carry-player`; 1,176 on its own) and r8/quests' 190 (the
        // has-check before the call, `patina.has.<C>`; 1,095 on its own), gated at
        // that and a tenth.
        ("the caller's first call between mods", first, 1_503),
        // r8/quests (Q37): each call asks first whether the entity carries the
        // component, 6 bytes more a function (210), gated at that and a tenth.
        ("a second function called", second, 231),
        ("a component's three `pub fn`s offered", offer, 2_987),
    ] {
        eprintln!("gate: {what}: {measured} (gate {gate})");
        assert!(
            measured <= gate,
            "{what}: {measured} B is over its gate of {gate}"
        );
    }
}

/// A `pub` component is on its mod's surface with its `pub` events, even with no
/// `pub` function, and a dependent names it [K2e, K2b; base-lib-1]: `with Hinge` on
/// another entity checks. Its private event and function stay with its mod.
#[test]
fn a_pub_component_and_its_pub_events_are_on_the_surface() {
    let Some(backend) = backend() else { return };
    let hinge = "pub component Hinge {
    var open = false
    pub event opened
    pub event swung(by: Entity)
    event creaked
    fn toggle() { open = !open }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/hinge.pta", hinge.to_string());
    let b = db.build("doors", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("doors");
    assert_eq!(
        surface.text,
        "pub component Hinge {\n    pub event opened\n    pub event swung(by: Entity)\n}\n\n"
    );
    let user = "component Knocker {
    var knocks = 0
    on use(user: Entity) {
        if let d: Entity with Hinge = user {
            knocks += 1
        }
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/knocker.pta", user.to_string());
    db.set_interfaces(vec![surface]);
    let b = db.build(MOD, &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
}

/// The door mod: a `pub` component with a `pub` event and a `pub` function.
const DOORS: &str = "pub component Hinge {
    var open = false
    pub event opened
    pub fn toggle() {
        open = !open
        if open { emit opened }
    }
}
";

/// A game's door: it needs the door mod's hinge on its entity, calls it there and
/// hears its event.
const DOOR: &str = "component LockedDoor {
    needs hinge: Hinge
    on use(user: Entity) {
        hinge.toggle()
    }
}
component DoorLog {
    needs hinge: Hinge
    var heard = 0
    on hinge.opened {
        heard += 1
    }
}
";

/// The game's door built against the door mod, which keys in `namespace` if given.
fn door(backend: &Arc<Backend>, namespace: Option<&str>) -> patina_db::Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_namespace(namespace.map(str::to_string));
    db.set_file("scripts/doors.pta", DOORS.to_string());
    let b = db.build("doors", &Default::default());
    assert!(
        errors(&b).is_empty(),
        "the door mod builds: {:?}",
        errors(&b)
    );
    let surface = db.interface("doors");
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/door.pta", DOOR.to_string());
    db.set_interfaces(vec![surface]);
    db.build(MOD, &Default::default())
}

/// `needs` a dependency's component [K2a] and hearing its `pub` event [K2b]: the
/// mod reads the hinge's base part to know a run may go, hears the event by its
/// key in the door mod's namespace (and says so in its handler scope), and calls
/// `toggle` on its own entity through the host: the component by the door mod's
/// namespace, the function by its id (K1).
#[test]
fn a_component_needs_a_dependencys_and_hears_its_event() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    for (namespace, ns) in [(None, "doors"), (Some("base"), "base")] {
        let b = door(&backend, namespace);
        assert!(errors(&b).is_empty(), "{:?}", errors(&b));
        let linked = linked(b);
        let decls = declared(&backend, &linked);
        let text = format!("{decls:?}");
        assert!(text.contains(&format!("\"{ns}:hinge.opened\"")), "{text}");
        // The run goes only where the hinge is: its base part is read.
        let hinge = patina_manifold::xcalls::component_type(ns, "Hinge");
        let t = Types::new(&backend.resolve);
        let v = &backend.resolved.version;
        let calls = format!("manifold:interop/calls@{v}");
        let (call_po, _, _) = t
            .result_payload(&t.result_of(&calls, "call").unwrap())
            .unwrap();
        let called = Rc::new(RefCell::new(Vec::new()));
        let mut h = Scripted::new();
        h.parts
            .insert((2, part("locked_door")), default_of(&decls, "locked_door"));
        h.parts.insert((2, hinge), Vec::new());
        let c = Rc::clone(&called);
        h.on("manifold:interop/calls#call", move |cx, args| {
            c.borrow_mut().push((
                args[1].i64() as u64,
                args[2].i64() as u64,
                args[3].i64() as u64,
            ));
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + call_po, 0);
            cx.u32(rp + call_po + 4, 0);
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        run.dispatch("LockedDoor", "use", (2, 20), (4, 40)).unwrap();
        assert_eq!(
            called.borrow().as_slice(),
            [(
                2,
                hinge,
                patina_manifold::xcalls::function_id("doors::Hinge.toggle")
            )],
            "toggle, on the door's own entity"
        );
        // An entity without the hinge: the door doesn't run.
        let mut h = Scripted::new();
        h.parts
            .insert((3, part("locked_door")), default_of(&decls, "locked_door"));
        h.on("manifold:interop/calls#call", |_, _| {
            panic!("nothing is called")
        });
        let mut run = Run::new(&linked, h);
        run.dispatch("LockedDoor", "use", (3, 30), (4, 40)).unwrap();
    }
}

/// Client code and a block still need only their own mod's components [K2a].
#[test]
fn client_code_needs_only_its_own_mods() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/doors.pta", DOORS.to_string());
    let surface = db.interface("doors");
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/look.pta",
        "client component Creak {\n    needs hinge: Hinge\n}\n".to_string(),
    );
    db.set_interfaces(vec![surface]);
    let b = db.build(MOD, &Default::default());
    assert_eq!(
        errors(&b),
        [(
            "P0223",
            "`Hinge` is `doors`'s: client code needs only its own mod's components".to_string()
        )]
    );
}

/// A dependency's `pub var`, read [K2b; the owner, 2026-11-20]: it is on the
/// surface as written, its mod makes a function that reads it (whether or not it
/// reads it itself), and a dependent's read, on another entity or on its own through
/// `needs`, is a call of that function through the host. An amount reads as how much
/// it holds. A var that isn't `pub` stays private.
#[test]
fn a_dependencys_pub_var_is_read_through_its_function() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let bank = "pub amount Gold

pub component Vault {
    pub sync(owner) var balance: Gold = Gold.zero
    pub var visits = 0
    var secret = 7
    pub fn visit() { visits += 1 }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/bank.pta", bank.to_string());
    let b = db.build("bank", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let callee = b.linked.expect("the bank links");
    for f in ["Vault.balance#get", "Vault.visits#get"] {
        assert!(callee.pir.function(f).is_some(), "{f} is made");
    }
    assert!(callee.pir.function("Vault.secret#get").is_none());
    // Declared as functions other mods call, by the bank's names.
    let declared_by_bank = declared(&backend, &callee);
    let names: Vec<String> = items(at(at(&declared_by_bank, "calls"), "functions"))
        .iter()
        .map(|f| text(at(f, "name")).to_string())
        .collect();
    for f in ["bank::Vault.balance#get", "bank::Vault.visits#get"] {
        assert!(names.iter().any(|n| n == f), "{f} in {names:?}");
    }
    let surface = db.interface("bank");
    assert!(
        surface.text.contains(
            "pub component Vault {\n    pub sync(owner) var balance: Gold = Gold.zero\n    pub var visits = 0\n    pub fn visit()\n}"
        ),
        "{}",
        surface.text
    );
    let teller = "component Teller {
    var seen = 0
    on use(user: Entity) {
        if let v: Entity with Vault = user {
            seen = v.Vault.visits + v.Vault.balance
        }
    }
}
component Guard {
    needs vault: Vault
    var count = 0
    on use(user: Entity) {
        count = vault.visits
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/teller.pta", teller.to_string());
    db.set_interfaces(vec![surface.clone()]);
    let b = db.build(MOD, &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let caller = b.linked.expect("the teller links");
    let decls = declared(&backend, &caller);
    // Reading the private var is an error.
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/snoop.pta",
        "component Snoop {\n    var n = 0\n    on use(user: Entity) {\n        if let v: Entity with Vault = user {\n            n = v.Vault.secret\n        }\n    }\n}\n"
            .to_string(),
    );
    db.set_interfaces(vec![surface]);
    assert!(!errors(&db.build(MOD, &Default::default())).is_empty());

    // The guard's read on its own entity: one call, of `visits#get`, on entity 2.
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("guard")), default_of(&decls, "guard"));
    let vault = patina_manifold::xcalls::component_type("bank", "Vault");
    h.parts.insert((2, vault), Vec::new());
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        c.borrow_mut()
            .push((args[1].i64() as u64, args[3].i64() as u64));
        // An answer of 5 (zigzag 10), as the getter's bytes.
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&[10]);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, 1);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Guard", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        called.borrow().as_slice(),
        [(
            2,
            patina_manifold::xcalls::function_id("bank::Vault.visits#get")
        )]
    );
}

/// K2g (base-lib-2): a team and an optional cross between mods. A dependency's
/// `pub fn` takes a `Team` and gives a `Team?` or an `Entity?`; a dependent calls
/// them, and the values go through the host as bytes: a team by its lasting id (a
/// `Team?`'s `none` is 0), an `Entity?` as whether it is there, then its handle and id.
#[test]
fn a_team_and_an_optional_cross_between_mods() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let board = "pub component Board {
    var best = 0
    pub fn award(points: int, to: Team) { best += points }
    pub fn leader() -> Team? { return none }
    pub fn champion() -> Entity? { return none }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/board.pta", board.to_string());
    let b = db.build("scores", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("scores");
    let game = "component Judge {
    var led = false
    var crowned = false
    on use(user: Entity) {
        if let s: Entity with Board = user {
            if let t = s.Board.leader() {
                s.Board.award(1, to: t)
                led = true
            }
            if let c = s.Board.champion() { crowned = true }
        }
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/judge.pta", game.to_string());
    db.set_interfaces(vec![surface]);
    let b = db.build(MOD, &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let caller = b.linked.expect("the judge links");
    let decls = declared(&backend, &caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let leader = patina_manifold::xcalls::function_id("scores::Board.leader");
    let champion = patina_manifold::xcalls::function_id("scores::Board.champion");
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("judge")), default_of(&decls, "judge"));
    let board_type = patina_manifold::xcalls::component_type("scores", "Board");
    h.parts.insert((4, board_type), Vec::new());
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        let function = args[3].i64() as u64;
        let sent = cx.bytes(args[4], args[5]);
        c.borrow_mut().push((function, sent));
        // The leader: team 77; the champion: none (a `false` byte).
        let answer: Vec<u8> = if function == leader {
            vec![77]
        } else if function == champion {
            vec![0]
        } else {
            vec![]
        };
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&answer);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, answer.len() as u32);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Judge", "use", (2, 20), (4, 40)).unwrap();
    let award = patina_manifold::xcalls::function_id("scores::Board.award");
    assert_eq!(
        called.borrow().as_slice(),
        [
            (leader, vec![]),
            // 1 point (zigzag 2) to team 77.
            (award, vec![2, 77]),
            (champion, vec![]),
        ]
    );
    let judge = run.host().parts[&(2, part("judge"))].clone();
    assert_eq!(judge, vec![1, 0], "led, and not crowned");
}

/// A `pub` function that computes from one value other than an entity is no brain
/// hook: a brain hands a hook only the entity it is about (base-lib-2; before, a
/// `pub fn of(team: Team) -> int` of a `pub` component was made a hook that called it
/// with an entity's two values, and the build failed with P0990).
#[test]
fn a_pub_fn_of_a_team_is_no_hook() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/board.pta",
        "pub component Board {\n    sync var points: [Team: int] = [:]\n    pub fn of(team: Team) -> int { return points[team] ?? 0 }\n    pub fn near(e: Entity) -> int { return 1 }\n}\n"
            .to_string(),
    );
    let b = db.build("scores", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
}

/// A parameter's default (base-lib-3; was P0911): a dependent's call that leaves it
/// out passes the default its surface writes, and one that gives it passes that.
#[test]
fn a_dependencys_default_fills_the_call() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/pinger.pta",
        "pub component Pinger {\n    var heard = 0\n    pub fn ping(n: int = 7) { heard += n }\n}\n"
            .to_string(),
    );
    let b = db.build("pings", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("pings");
    assert!(
        surface.text.contains("pub fn ping(n: int = 7)"),
        "{}",
        surface.text
    );
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/caller.pta",
        "component Caller {\n    on use(user: Entity) {\n        if let p: Entity with Pinger = user {\n            p.Pinger.ping()\n            p.Pinger.ping(n: 2)\n        }\n    }\n}\n"
            .to_string(),
    );
    db.set_interfaces(vec![surface]);
    let b = db.build(MOD, &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let caller = b.linked.expect("the caller links");
    let decls = declared(&backend, &caller);
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("caller")), default_of(&decls, "caller"));
    h.parts.insert(
        (
            4,
            patina_manifold::xcalls::component_type("pings", "Pinger"),
        ),
        Vec::new(),
    );
    let s = Rc::clone(&sent);
    h.on("manifold:interop/calls#call", move |cx, args| {
        s.borrow_mut().push(cx.bytes(args[4], args[5]));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + call_po, 0);
        cx.u32(rp + call_po + 4, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&caller, h);
    run.dispatch("Caller", "use", (2, 20), (4, 40)).unwrap();
    // 7 (zigzag 14) when left out, then 2 (zigzag 4).
    assert_eq!(sent.borrow().as_slice(), [vec![14], vec![4]]);
}

/// A setting typed by a dependency's component (`let lever: Lever`) points at a
/// placed thing carrying it: the dependent hears its event through the setting and
/// calls its functions, and reads its `pub var`, on that thing [K2d; base-lib-4].
#[test]
fn a_setting_typed_by_a_dependencys_component() {
    use patina_interp::scripted::Scripted;
    use patina_wasm::abi::Types;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/lever.pta",
        "pub component Lever {\n    pub var pulls = 0\n    pub event pulled()\n    pub fn pull(times: int) { pulls += times }\n}\npub component Zone {\n    pub fn size() -> int {\n        return 4\n    }\n}\n"
            .to_string(),
    );
    let b = db.build("levers", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("levers");
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/gate.pta",
        "component Gate {\n    let lever: Lever\n    let hill: Zone\n    var heard = 0\n    on lever.pulled {\n        heard += 1\n    }\n    on use(user: Entity) {\n        lever.pull(times: 2)\n        heard += lever.pulls\n        heard += hill.size()\n    }\n}\n"
            .to_string(),
    );
    db.set_interfaces(vec![surface]);
    let b = db.build(MOD, &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let gate = b.linked.expect("the gate links");
    let decls = declared(&backend, &gate);
    let text = format!("{decls:?}");
    assert!(text.contains("\"levers:lever.pulled\""), "{text}");
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let lever = patina_manifold::xcalls::component_type("levers", "Lever");
    let pull = patina_manifold::xcalls::function_id("levers::Lever.pull");
    let zone = patina_manifold::xcalls::component_type("levers", "Zone");
    let size = patina_manifold::xcalls::function_id("levers::Zone.size");
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("gate")), default_of(&decls, "gate"));
    // The lever is the placed thing 9 and the hill 11: the settings part's fields,
    // each the engine's entity reference (a handle, none here, then the lasting id).
    let mut settings = default_of(&decls, "gate--settings");
    assert_eq!(settings, [0, 0, 0, 0], "two references to nothing");
    settings[1] = 9;
    settings[3] = 11;
    h.parts.insert((2, part("gate--settings")), settings);
    h.parts.insert((9, lever), Vec::new());
    h.parts.insert((11, zone), Vec::new());
    // A placed thing's lasting id, found: its handle, the same number here.
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        Ok(vec![])
    });
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        let function = args[3].i64() as u64;
        c.borrow_mut()
            .push((args[1].i64() as u64, args[2].i64() as u64, function == pull));
        // `pull` gives nothing, the getter of `pulls` 5 (zigzag 10), `size` 4.
        let reply = if function == pull {
            vec![]
        } else if function == size {
            vec![8]
        } else {
            vec![10]
        };
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&reply);
        cx.u8(rp, 0);
        cx.u32(rp + call_po, at);
        cx.u32(rp + call_po + 4, reply.len() as u32);
        Ok(vec![])
    });
    let mut run = Run::new(&gate, h);
    run.dispatch("Gate", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        called.borrow().as_slice(),
        [(9, lever, true), (9, lever, false), (11, zone, false)],
        "pull, the getter, both on the placed lever; the hill's own `size`, not the \
         prelude's Zone"
    );
    let gate_part = run.host().parts[&(2, part("gate"))].clone();
    assert_eq!(gate_part, vec![18], "heard: 5 + 4");
}

/// A dependency's realm component: its event heard as `on realm.<event>`, and its
/// `pub fn` called as `realm.<fn>(player, …)` on the realm the player is in [K7;
/// base-lib-4].
#[test]
fn a_dependencys_realm_event_and_function() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/happenings.pta",
        "pub component Happenings {\n    pub event happened(player: Player, amount: int)\n    pub fn report(player: Player, amount: int) {\n        emit happened(player, amount: amount)\n    }\n}\n"
            .to_string(),
    );
    let b = db.build("stream", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("stream");
    let book = |body: &str| {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file(
            "scripts/book.pta",
            format!(
                "component Book {{\n    var heard = 0\n    on realm.happened(player: Player, amount: int) {{\n        heard += amount\n    }}\n    on use(user: Player) {{\n        {body}\n    }}\n}}\n"
            ),
        );
        db.set_interfaces(vec![surface.clone()]);
        db.build(MOD, &Default::default())
    };
    let b = book("realm.report(user, amount: 3)");
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let decls = declared(&backend, &b.linked.expect("the book links"));
    let text = format!("{decls:?}");
    assert!(text.contains("\"stream:happenings.happened\""), "{text}");
    let b = book("realm.report(amount: 3)");
    assert_eq!(first_error(&b).0, "P0228");
}

/// A dependency's `extend` function (base's motion shortcuts): on its surface as a
/// signature, marked safe in predicted code when its body is; called from another
/// mod on the caller's own value (`entity.motion.pull(…)`), in predicted code too,
/// as a free function of its mod, the receiver first [K2c, K3; base-lib-4, Q8].
#[test]
fn a_dependencys_extend_function_runs_as_its_mod() {
    use patina_interp::scripted::Scripted;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/pull.pta",
        "pub struct Pull: Motion {\n    toward: Vec3\n    speed: speed\n\n    fn step(body: Body, input: StepInput) -> Step {\n        let to = toward - body.position\n        if to.length <= speed * input.dt {\n            return .keep(to / input.dt)\n        }\n        return .keep(to.normal * speed)\n    }\n}\n\nextend Motions {\n    pub fn pull(toward: Vec3, speed: speed, until: Until) {\n        start(Pull(toward, speed), until: until)\n    }\n}\n"
            .to_string(),
    );
    let b = db.build("motions", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("motions");
    assert!(
        surface.text.contains(
            "extend Motions {\n    pub fn pull(toward: Vec3, speed: speed, until: Until) // predicted on its first\n}"
        ),
        "{}",
        surface.text
    );
    let hook = |body: &str| {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file(
            "scripts/hook.pta",
            format!("component Hook {{\n    let speed = 18m/s\n{body}}}\n"),
        );
        db.set_interfaces(vec![surface.clone()]);
        db.build(MOD, &Default::default())
    };
    // In predicted code, on the presser's own body.
    let b = hook(
        "    predicted on press(@game:grapple) {\n        let hit = entity.aim.trace(within: 30m, hits: .blocks) ?? return\n        entity.motion.pull(toward: hit.point, speed: speed, until: .released(@game:grapple))\n    }\n",
    );
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    // Run: a free call of `motions::Motions.pull`, the receiver (2, 20) first.
    let b = hook(
        "    on use(user: Entity) {\n        entity.motion.pull(toward: .up, speed: speed, until: .itself)\n    }\n",
    );
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let linked = b.linked.expect("the hook links");
    let decls = declared(&backend, &linked);
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let calls = format!("manifold:interop/calls@{v}");
    let target = t.param_of(&calls, "call", "target").unwrap();
    let free = t.case(&target, "free").unwrap();
    let (call_po, _, _) = t
        .result_payload(&t.result_of(&calls, "call").unwrap())
        .unwrap();
    let pull = patina_manifold::xcalls::function_id("motions::Motions.pull");
    let called = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("hook")), default_of(&decls, "hook"));
    h.parts.insert(
        (2, part("hook--settings")),
        default_of(&decls, "hook--settings"),
    );
    let c = Rc::clone(&called);
    h.on("manifold:interop/calls#call", move |cx, args| {
        let bytes = cx.bytes(args[4], args[5]);
        c.borrow_mut().push((
            args[0].i32() as u32,
            args[3].i64() as u64,
            bytes[..2].to_vec(),
        ));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + call_po, 0);
        cx.u32(rp + call_po + 4, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Hook", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        called.borrow().as_slice(),
        [(free, pull, vec![2, 20])],
        "a free call, its receiver first"
    );
}

/// K1c: a game starts a dependency's motion itself (`entity.motion.start(Pull(…))`),
/// not only through its shortcut. The dependency's surface says its struct offers the
/// host's `Motion`, so the call checks; the kind started is the struct's mod's
/// (`motions:pull`), on the server and in predicted code alike, while the game's own
/// motion stays the game's (`game:hop`) [the owner's decisions, 2026-12-04].
#[test]
fn a_game_starts_a_dependencys_motion_itself() {
    use patina_interp::scripted::Scripted;
    use std::cell::RefCell;
    use std::rc::Rc;
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/pull.pta",
        "pub struct Pull: Motion {\n    toward: Vec3\n    speed: speed\n\n    fn step(body: Body, input: StepInput) -> Step {\n        return .keep((toward - body.position).normal * speed)\n    }\n}\n"
            .to_string(),
    );
    let b = db.build("motions", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let surface = db.interface("motions");
    assert!(
        surface
            .text
            .contains("pub struct Pull: Motion {\n    toward: Vec3\n    speed: speed\n}"),
        "{}",
        surface.text
    );
    let hook = |body: &str| {
        let mut db = Db::new(Arc::clone(&backend));
        db.set_assets(assets());
        db.set_file(
            "scripts/hook.pta",
            format!(
                "struct Hop: Motion {{\n    climb: speed\n\n    fn step(body: Body, input: StepInput) -> Step {{\n        let up: Vec3 = .up\n        return .keep(up * climb)\n    }}\n}}\n\ncomponent Hook {{\n    let speed = 18m/s\n{body}}}\n"
            ),
        );
        db.set_interfaces(vec![surface.clone()]);
        db.build(MOD, &Default::default())
    };
    // Predicted, on the presser's own body: the effect both machines record is the
    // dependency's kind, and the game's own struct is still the game's.
    let b = hook(
        "    predicted on press(@game:grapple) {\n        let hit = entity.aim.trace(within: 30m, hits: .blocks) ?? return\n        entity.motion.start(Pull(toward: hit.point, speed: speed), until: .released(@game:grapple))\n    }\n\n    predicted on press(@game:cast) {\n        entity.motion.start(Hop(climb: 4m/s), until: .after(0.5s))\n    }\n",
    );
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let linked = b.linked.expect("the hook links");
    let kinds: Vec<&str> = linked
        .pir
        .effects
        .iter()
        .filter(|e| e.kind == 3)
        .map(|e| e.key.as_str())
        .collect();
    assert!(kinds.contains(&"motions:pull"), "{kinds:?}");
    assert!(kinds.contains(&"game:hop"), "{kinds:?}");
    assert!(!kinds.contains(&"game:pull"), "{kinds:?}");
    // On the server: the host is asked to start `motions:pull`, with the struct's
    // bytes as the dependency's step reads them (three floats, then the speed).
    let b = hook(
        "    on use(user: Entity) {\n        entity.motion.start(Pull(toward: .up, speed: speed))\n        entity.motion.start(Hop(climb: 2m/s))\n    }\n",
    );
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let linked = b.linked.expect("the hook links");
    let decls = declared(&backend, &linked);
    let started = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &decls, 2, false);
    let s = Rc::clone(&started);
    h.on("manifold:entity/motion#start", move |cx, args| {
        let kind = String::from_utf8(cx.bytes(args[1], args[2])).unwrap();
        let bytes = cx.bytes(args[3], args[4]);
        s.borrow_mut().push((kind, bytes.len()));
        ok(cx, args)
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Hook", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        started.borrow().as_slice(),
        [
            ("motions:pull".to_string(), 32),
            ("game:hop".to_string(), 8)
        ],
        "the dependency's kind, then the game's own"
    );
}

/// What a dependent uses of a dependency's `pub var`, `pub let` and event, the
/// dependency declares, by the same names (e2e `surface.rs`) [X4].
#[test]
fn a_dependencys_pub_let_and_var_getters_are_declared_as_used() {
    let Some(backend) = backend() else { return };
    let belts = "pub component Conveyor {
    pub let speed = 3
    pub var load = 0
    pub event loaded

    pub fn tell() {
        emit loaded
    }
}

component Loader {
    needs belt: Conveyor

    on use(user: Entity) {
        belt.load += 5
        belt.tell()
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/main.pta", belts.to_string());
    let b = db.build("belts", &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let callee = b.linked.expect("the belts link");
    let names = |decls: &patina_host::Value, list: &str| -> Vec<String> {
        items(at(at(decls, "calls"), list))
            .iter()
            .map(|f| text(at(f, "name")).to_string())
            .collect()
    };
    let offered = names(&declared(&backend, &callee), "functions");
    let surface = db.interface("belts");
    let watch = "import belts.Conveyor as Belt

component Watch {
    needs belt: Belt
    sync var seen = 0
    sync var fast = 0

    on belt.loaded {
        seen = belt.load
        fast = belt.speed
    }
}
";
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file("scripts/main.pta", watch.to_string());
    db.set_interfaces(vec![surface]);
    let b = db.build(MOD, &Default::default());
    assert!(errors(&b).is_empty(), "{:?}", errors(&b));
    let caller = b.linked.expect("the watch links");
    let used = names(&declared(&backend, &caller), "uses");
    assert!(!used.is_empty());
    for u in &used {
        assert!(
            offered.contains(u),
            "{u} is used, and belts offers {offered:?}"
        );
    }
}

/// Q37: a call to a dependency's component asks first whether the entity carries it
/// (a read of the component's base part) and fails the run in the engine's words when
/// it doesn't. The engine refuses a call to a component the entity doesn't carry only
/// once the caller's run has read that component; a player a game gave no purse would
/// otherwise be called anyway (base-quests' `CoinReward`, e2e
/// `base_questbook/runtime.rs`).
#[test]
fn a_call_to_a_dependencys_component_asks_first_whether_the_entity_carries_it() {
    let Some(backend) = backend() else { return };
    let caller = linked(payer(
        &backend,
        "component Payer {\n    on use(user: Entity with CoinPurse) {\n        user.CoinPurse.tip(1)\n    }\n}\n",
        &[],
    ));
    let entry = patina_ir::remote_entry("cash::CoinPurse.tip");
    let printed =
        patina_ir::print::function(caller.pir.function(&entry).expect("the call's entry"));
    let has = patina_ir::lower::has_component("CoinPurse");
    let asked = printed.find(&has).unwrap_or_else(|| panic!("{printed}"));
    let failed = printed
        .find("patina.host.fail_here")
        .unwrap_or_else(|| panic!("{printed}"));
    let called = printed
        .find("patina.host.xcall")
        .unwrap_or_else(|| panic!("{printed}"));
    assert!(
        asked < failed && failed < called,
        "asked, then the call: {printed}"
    );
    assert!(
        caller.pir.function(&has).is_some(),
        "the read of the purse's base part"
    );
}
