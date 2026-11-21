//! What a linked module holds (review findings BK1, BK2, BK12 and the depth of the
//! backend's passes). Fails without an engine.

mod review_backend_support;

use std::collections::BTreeMap;

use review_backend_support::*;

fn mod_files(name: &str) -> Vec<(String, String)> {
    let dir = root().join("tests/mods").join(name).join("scripts");
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "pta"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

/// BK1: the glue pushed the same helper twice (a mod with a world system and an
/// entity system got every skip function twice), and `assemble` let the second of
/// a name win. Every function of a linked module has its own name.
#[test]
fn bk1_a_linked_module_names_each_function_once() {
    let Some(backend) = backend() else { return };
    // King of the hill has a world system, an entity system and a task system.
    let files = mod_files("patina-koth");
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let linked = linked(build(&backend, &files));
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for f in &linked.pir.functions {
        *seen.entry(f.name.as_str()).or_default() += 1;
    }
    let twice: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).collect();
    assert!(twice.is_empty(), "defined more than once: {twice:?}");
    // Both systems are there. (Since rung 13 neither walks a whole `HostEvent`:
    // each reads only the kinds it declares, so no skip function is shared.)
    assert!(seen.contains_key("patina.sys.world") && seen.contains_key("patina.sys.entity"));
}

/// BK1, the review's repro: a function named like an event its component handles
/// used to replace the handler silently. The checker refuses it (P0416, pt-sema),
/// so nothing is linked.
#[test]
fn bk1_a_function_named_like_a_handled_event_links_nothing() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "x.pta",
            "component X {
    sync var n = 0
    on use(other) { n += 1 }
    fn use(who: Entity) { n += 100 }
}
",
        )],
    );
    assert_eq!(first_error(&b).0, "P0416");
    assert!(b.linked.is_none());
}

/// BK2 = P8: two components whose names become one part key were linked with one
/// decoding the other's bytes. The checker refuses it at the second declaration
/// (P0415); the backend refuses it too, whatever reaches it.
#[test]
fn bk2_two_things_under_one_engine_key_do_not_link() {
    use patina_manifold::decls::distinct_keys;
    let t = patina_interp::front::typed(
        "component CoinPurse {
    sync var clicks = 0
    on use(other) { clicks += 1 }
}
component Coin_purse {
    sync var flag = true
    on use(other) { flag = false }
}
",
        &patina_sema::Assets::default(),
    );
    let err = distinct_keys(&t.components, &[], &[]).expect_err("one key, two components");
    assert!(
        err.contains("`CoinPurse`") && err.contains("`Coin_purse`") && err.contains("coin_purse"),
        "{err}"
    );
    let amounts = [
        "Coins".to_string(),
        "Co_ins".to_string(),
        "Gems".to_string(),
    ];
    assert!(distinct_keys(&[], &amounts[..1], &[]).is_ok());
    assert!(
        distinct_keys(&[], &amounts, &[]).is_ok(),
        "co_ins is not coins"
    );
    let clash = ["GoldCoins".to_string(), "Gold_coins".to_string()];
    assert!(distinct_keys(&[], &clash, &[]).is_err());
    let motions = ["PullFast".to_string(), "Pull_fast".to_string()];
    assert!(distinct_keys(&[], &[], &motions).is_err());
    // And through the whole build: an error, nothing linked.
    let Some(backend) = backend() else { return };
    let b = build(&backend, &[("purse.pta", &t.src)]);
    assert_eq!(first_error(&b).0, "P0415");
    assert!(b.linked.is_none());
}

/// BK12: the entity ops the engine's apply pass refused (the target went away
/// first) were logged only by the entity-event system, so a mod whose ops come
/// from a world event or a resumed call never heard of them. Every system of the
/// mod asks for them when it runs.
#[test]
fn bk12_every_system_logs_the_ops_the_engine_refused_late() {
    use patina_interp::Val;
    use patina_interp::scripted::Scripted;
    let Some(backend) = backend() else { return };
    // A world system and a task system, and no entity-event system.
    let linked = linked(build(
        &backend,
        &[(
            "sweeper.pta",
            "component Sweeper {
    sync var joined = 0
    fn later() {
        wait 1s
        entity.despawn()
    }
    on player_joined(player: Player) {
        joined += 1
        start later()
    }
}
",
        )],
    ));
    let has = |name: &str| linked.pir.functions.iter().any(|f| f.name == name);
    assert!(has("patina.sys.world") && has("patina.sys.tasks"));
    assert!(!has("patina.sys.entity"));
    for system in ["patina.sys.world", "patina.sys.tasks"] {
        let mut h = Scripted::new();
        h.on("manifold:world/world-time#tick", |_, _| {
            Ok(vec![Val::I64(7)])
        });
        // Nothing refused, nothing waiting: each a list with no items.
        for import in [
            "manifold:entity/entity#take-results",
            "manifold:core/host-events#take-events",
            "manifold:core/tasks#take-due",
            "manifold:core/tasks#take-lost",
        ] {
            h.on(import, |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                let at = cx.alloc(&[0]);
                cx.u32(rp, at);
                cx.u32(rp + 4, 1);
                Ok(vec![])
            });
        }
        let mut run = Run::new(&linked, h);
        run.call(system, &[Val::I32(1)]).unwrap();
        assert_eq!(
            run.host()
                .asked("manifold:entity/entity#take-results")
                .len(),
            1,
            "{system} asks for the refused ops"
        );
    }
}

/// Declarations format 15 (second engine wave): the entity-events system says
/// what it hears. Its script events by full key, and each entity-event kind for
/// the entities carrying the component that handles it, so a `touch` about a thing
/// that only hears `use` wakes nothing. Every kind the system declares is covered
/// by a row: the engine does not deliver a kind no row names.
#[test]
fn the_entity_system_declares_what_it_hears() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "scopes.pta",
            "component Lever {
    sync var pulled = 0
    event fired
    on use(other) {
        pulled += 1
        emit fired
    }
}

component Plate {
    sync var stepped = 0
    on touch(other) { stepped += 1 }
}

component Bell {
    needs lever: Lever
    sync var rung = 0
    on lever.fired { rung += 1 }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let handlers = items(at(&decls, "script.handlers"));
    let scopes = items(at(&decls, "script.handler_scopes"));
    assert_eq!(scopes.len(), 1, "one row, the entity system's: {scopes:?}");
    let row = &scopes[0];
    let system = text(at(row, "system"));
    let handler = handlers
        .iter()
        .find(|h| text(at(h, "system")) == system)
        .expect("the row is a handler system's");
    let keys: Vec<&str> = items(at(row, "script_events")).iter().map(text).collect();
    assert_eq!(keys, ["game:lever.fired"]);
    let entity: BTreeMap<&str, u64> = items(at(row, "entity"))
        .iter()
        .map(|e| (text(at(e, "component")), uint(at(e, "kinds"))))
        .collect();
    assert_eq!(
        entity.keys().copied().collect::<Vec<_>>(),
        ["lever", "plate"],
        "a row for each component that hears `use` or `touch`, by its logical name"
    );
    assert_eq!(entity["lever"].count_ones(), 1);
    assert_eq!(entity["plate"].count_ones(), 1);
    assert_ne!(entity["lever"], entity["plate"]);
    assert_eq!(
        entity.values().fold(0, |a, b| a | b),
        (mask(at(handler, "kinds")) >> entity_shift(&backend)) as u64,
        "every entity-event kind the system declares is covered by a row"
    );
    // The logical names are the ones the parts declare.
    let logical: Vec<&str> = items(at(&decls, "script.parts"))
        .iter()
        .map(|p| text(at(p, "logical")))
        .collect();
    for name in entity.keys() {
        assert!(logical.contains(name), "{name} in {logical:?}");
    }
}
