//! client-team (`specs/client-team-compiler.brief.md`): the compiler halves of
//! items-screens-1's E2 and E3 and reach-1's E1 and E2, compiled through every stage
//! against Manifold's real host bundle and run on a scripted host
//! (`patina_interp::scripted`). Fails without an engine.
//!
//! - server code reads a body's input (`entity.input.held(@a)`, `.value(@axis)`);
//! - client code hears this machine's presses once per input tick, and reads its own
//!   held actions, from the engine's `action_states` and `action_catalog`;
//! - a Local action is client code's alone (P0514), a button has no value (P0515),
//!   client code's presses aren't predicted (P0516) and are given no `held` (P0517);
//! - a team kind's code joins, leaves and disbands, and reads its own changes back;
//!   `player.teams(Kind)` lists a player's teams of one kind; other code can't change
//!   a team's members (P0871).

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_db::Build;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_sema::Assets;
use review_backend_support::*;

/// The test mod's actions: a Simulation button, a stick, and a Local button.
const ACTIONS: &str = r#"[
    (key: "game:charge", kind: Button, scope: Simulation),
    (key: "game:steer", kind: Axis2D, scope: Simulation),
    (key: "game:zoom", kind: Button, scope: Local),
]"#;

fn input_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/actions.ron", ACTIONS);
    a
}

fn built(src: &str) -> Build {
    let backend = backend().expect("an engine");
    build_with(&backend, &[("mod.pta", src)], input_assets())
}

fn refused(src: &str) -> (&'static str, String) {
    first_error(&built(src))
}

// ---- E3: a body's input in server code ------------------------------------------------

const GAUGE: &str = "component Gauge {
    var held = 0
    var steer = 0.0

    on use(other) {
        if entity.input.held(@game:charge) { held += 1 }
        steer = entity.input.value(@game:steer).x / 1m
    }
}
";

/// The offset of a result's payload, as the engine lays out `func`'s.
fn payload_of(backend: &patina_manifold::Backend, iface: &str, func: &str) -> u32 {
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let ret = t
        .result_of(&format!("{iface}@{}", backend.resolved.version), func)
        .unwrap();
    t.result_payload(&ret).unwrap().0
}

#[test]
fn server_code_reads_what_a_body_s_player_holds() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(&backend, &[("mod.pta", GAUGE)], input_assets()));
    let held_at = payload_of(&backend, "manifold:entity/entity", "input-held");
    let value_at = payload_of(&backend, "manifold:entity/entity", "input-value");
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert(
        (4, part("gauge")),
        Bytes::default().int(0).float(0.0).done(),
    );
    let asked: Rc<RefCell<Vec<(u64, String)>>> = Rc::default();
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/entity#input-held", move |cx, args| {
        seen.borrow_mut()
            .push((args[0].i64() as u64, cx.text(args[1], args[2])));
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + held_at, 1);
        Ok(vec![])
    });
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/entity#input-value", move |cx, args| {
        seen.borrow_mut()
            .push((args[0].i64() as u64, cx.text(args[1], args[2])));
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        for (k, v) in [-0.5f32, 0.25, 0.0].into_iter().enumerate() {
            cx.u32(rp + value_at + 4 * k as u32, v.to_bits());
        }
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Gauge", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        *asked.borrow(),
        [
            (4, "game:charge".to_string()),
            (4, "game:steer".to_string())
        ],
        "the body's handle and each action's key"
    );
    assert_eq!(
        run.host().parts[&(4, part("gauge"))],
        Bytes::default().int(1).float(-0.5).done()
    );
}

#[test]
fn a_refused_input_read_fails_the_run_in_words() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(&backend, &[("mod.pta", GAUGE)], input_assets()));
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let iface = format!("manifold:entity/entity@{}", backend.resolved.version);
    let ret = t.result_of(&iface, "input-held").unwrap();
    let (po, _, err) = t.result_payload(&ret).unwrap();
    let err = err.unwrap();
    let other = t.case(&err, "other").unwrap();
    let words = po + t.variant_payload(&err).unwrap();
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert(
        (4, part("gauge")),
        Bytes::default().int(0).float(0.0).done(),
    );
    h.on("manifold:entity/entity#input-held", move |cx, args| {
        let rp = args[3].i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + po, other as u8);
        let at = cx.alloc(b"unknown-action");
        cx.u32(rp + words, at);
        cx.u32(rp + words + 4, 14);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    assert!(
        run.dispatch("Gauge", "use", (4, 40), (5, 50)).is_err(),
        "the run fails"
    );
    let said = run.host().failing.join(" | ");
    assert!(
        said.contains("the player's input was not read") && said.contains("unknown-action"),
        "{said}"
    );
}

// ---- the checks ------------------------------------------------------------------------

#[test]
fn a_local_action_is_client_code_s_alone() {
    let (code, words) = refused(
        "component Lens {
    var zooms = 0
    on press(@game:zoom) { zooms += 1 }
}
",
    );
    assert_eq!(code, "P0514", "{words}");
    assert!(
        words.contains("@game:zoom") && words.contains("Local"),
        "{words}"
    );
    let (code, words) = refused(
        "component Lens {
    var zooms = 0
    on use(other) {
        if entity.input.held(@game:zoom) { zooms += 1 }
    }
}
",
    );
    assert_eq!(code, "P0514", "{words}");
    // A Simulation action is the server's to hear too.
    let b = built(
        "component Lens {
    var charges = 0
    on press(@game:charge) {
        if entity.input.held(@game:charge) { charges += 1 }
    }
}
",
    );
    linked(b);
}

#[test]
fn a_button_has_no_value() {
    let (code, words) = refused(
        "component Lens {
    var x = 0.0
    on use(other) {
        x = entity.input.value(@game:charge).x / 1m
    }
}
",
    );
    assert_eq!(code, "P0515", "{words}");
    assert!(words.contains("button"), "{words}");
}

#[test]
fn client_code_s_presses_are_this_machine_s_own() {
    let hook = "component Hook {\n    sync var n = 0\n}\n";
    let (code, words) = refused(&format!(
        "{hook}client component Lens {{
    needs hook: Hook
    var zooms = 0
    predicted on press(@game:zoom) {{ zooms += 1 }}
}}
"
    ));
    assert_eq!(code, "P0516", "{words}");
    let (code, words) = refused(&format!(
        "{hook}client component Lens {{
    needs hook: Hook
    var zooms = 0
    on release(@game:zoom, held: time) {{ zooms += 1 }}
}}
"
    ));
    assert_eq!(code, "P0517", "{words}");
    assert!(words.contains("held"), "{words}");
}

// ---- E2: client code's presses and held actions ---------------------------------------

const LENS: &str = "component Hook {
    sync var n = 0
}

client component Lens {
    needs hook: Hook
    var zooms = 0
    var lets_go = 0
    var held_frames = 0
    var steer = 0.0

    on press(@game:zoom) {
        zooms += 1
    }

    on release(@game:zoom) {
        lets_go += 1
    }

    on frame {
        if me.input.held(@game:zoom) { held_frames += 1 }
        steer = me.input.value(@game:steer).x / 1m
    }
}
";

/// `manifold:local_player`: the body 4, a lasting id, the connection 9.
fn local_player() -> Vec<u8> {
    let mut b = Vec::new();
    varint(4, &mut b);
    b.extend([7u8; 16]);
    varint(9, &mut b);
    b
}

/// `manifold:action_catalog_view`: the keys by view handle.
fn catalog(keys: &[&str]) -> Vec<u8> {
    let mut b = Vec::new();
    varint(keys.len() as u64, &mut b);
    for k in keys {
        varint(k.len() as u64, &mut b);
        b.extend(k.as_bytes());
    }
    b
}

/// `manifold:action_states_view`: the tick, the three bit sets (each a list of
/// bytes, a bit per handle), no press counts, and the values.
fn states(tick: u64, held: u8, pressed: u8, released: u8, values: &[(u16, [f32; 3])]) -> Vec<u8> {
    let mut b = Vec::new();
    varint(tick, &mut b);
    for bits in [held, pressed, released] {
        varint(1, &mut b);
        b.push(bits);
    }
    varint(0, &mut b);
    varint(values.len() as u64, &mut b);
    for (h, v) in values {
        varint(u64::from(*h), &mut b);
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    b
}

/// The lens's client vars on entity 4, as client code wrote them.
fn lens(run: &mut Run<'_>) -> Vec<i64> {
    let bytes = &run.host().parts[&(4, part("lens--client"))];
    let mut at = 0;
    let mut ints = Vec::new();
    for _ in 0..3 {
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = bytes[at];
            at += 1;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        ints.push(((v >> 1) as i64) ^ -((v & 1) as i64));
    }
    ints
}

#[test]
fn client_code_hears_this_machine_s_presses_and_reads_its_held_actions() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(&backend, &[("lens.pta", LENS)], input_assets()));
    let decls = declared(&backend, &linked);
    let res = &backend.bundle.description.resources;
    let (me_id, catalog_id, states_id) = (
        res["local_player"].type_id,
        res["action_catalog"].type_id,
        res["action_states"].type_id,
    );
    // The press system is a client tick's, and reads whose body it is, the catalog
    // and the tick's states; the frame system reads them too.
    let client: Vec<&patina_host::Value> = items(at(&decls, "client"))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .collect();
    let names: Vec<&str> = client.iter().map(|s| text(at(s, "name"))).collect();
    assert_eq!(names, ["patina_input", "patina_frame"]);
    for s in &client {
        let mut reads: Vec<u64> = items(at(s, "read_set")).iter().map(uint).collect();
        reads.sort_unstable();
        let mut want = vec![me_id, catalog_id, states_id];
        want.sort_unstable();
        assert_eq!(reads, want, "{}", text(at(s, "name")));
    }

    // The keys in another order than the mod's: a handle is found by key.
    let keys = ["game:charge", "game:zoom", "game:steer", "other:thing"];
    let view: Rc<RefCell<Vec<u8>>> = Rc::new(RefCell::new(states(1, 0, 0, 0, &[])));
    let mut h = Scripted::new();
    fresh(&mut h, &decls, 4, true);
    let now = Rc::clone(&view);
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let id = args[1].i64() as u64;
            let bytes = match id {
                _ if id == me_id => local_player(),
                _ if id == catalog_id => catalog(&keys),
                _ if id == states_id => now.borrow().clone(),
                other => panic!("read resource {other}"),
            };
            cx.list_at(rp, 1, 4, &bytes);
            Ok(vec![])
        },
    );
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let p = cx.alloc(&4u64.to_le_bytes());
            cx.u32(rp, p);
            cx.u32(rp + 4, 1);
            Ok(vec![])
        },
    );
    h.on("manifold:render/world-overlay#draw-frame", ok);
    let mut run = Run::new(&linked, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    let tick = |run: &mut Run<'_>| {
        run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
            .unwrap();
    };
    let frame = |run: &mut Run<'_>| {
        run.call("patina.export.run_system", &[Val::I32(1), Val::I32(1)])
            .unwrap();
    };
    // Nothing pressed: the press handler doesn't run; the frame reads nothing held.
    tick(&mut run);
    frame(&mut run);
    assert_eq!(lens(&mut run), [0, 0, 0]);
    // Zoom (handle 1) pressed and held, the stick (handle 2) at -0.5: one press a
    // tick, held each frame.
    *view.borrow_mut() = states(2, 0b10, 0b10, 0, &[(2, [-0.5, 0.0, 0.0])]);
    tick(&mut run);
    frame(&mut run);
    frame(&mut run);
    assert_eq!(lens(&mut run), [1, 0, 2]);
    // Still held, no new edge.
    *view.borrow_mut() = states(3, 0b10, 0, 0, &[]);
    tick(&mut run);
    frame(&mut run);
    assert_eq!(lens(&mut run), [1, 0, 3]);
    // Let go.
    *view.borrow_mut() = states(4, 0, 0, 0b10, &[]);
    tick(&mut run);
    frame(&mut run);
    assert_eq!(lens(&mut run), [1, 1, 3]);
}

// ---- reach-1 E1, E2: teams changed and read back --------------------------------------

/// `Party` is a team kind (`game:party`, the test assets' `team_kind`).
const PARTY: &str = "component Party {
    var before = 0
    var after_leave = 0
    var after_join = 0
    var listed = 0
    var refused = 0

    on request shuffle(player: Player) {
        if let t = player.team(Party) {
            before = player.teams(Party).count
            t.leave(player)
            after_leave = 1
            if let gone = player.team(Party) { after_leave = 0 }
            t.join(player) ?? return
            if let back = player.team(Party) {
                if back == t { after_join = 1 }
            }
            listed = player.teams(Party).count
            match t.join(player) {
                .gone => { refused = 1 }
                .already_member => { refused = 2 }
                .one_per_player => { refused = 3 }
                .too_many_teams => { refused = 4 }
                else => {}
            }
            t.disband()
        }
    }
}
";

#[test]
fn a_team_kind_s_code_changes_its_teams_and_reads_them_back() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("party.pta", PARTY)]));
    let decls = declared(&backend, &linked);
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let iface = format!("manifold:entity/teams@{}", backend.resolved.version);
    let join = t.result_of(&iface, "join").unwrap();
    let (po, _, err) = t.result_payload(&join).unwrap();
    let err = err.unwrap();
    let other = t.case(&err, "other").unwrap() as u8;
    let words = po + t.variant_payload(&err).unwrap();
    let team_of = t.result_of(&iface, "team-of").unwrap();
    let (some_at, _) = t.option_payload(&team_of).unwrap();

    // The player's teams, as the engine's drafts make them; what was asked.
    let teams: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(vec![77]));
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("party")), default_of(&decls, "party"));
    players_mocks(&mut h, &backend, Vec::new);
    h.on("manifold:core/diagnostics#log", |_, _| Ok(vec![]));
    let (mine, log) = (Rc::clone(&teams), Rc::clone(&asked));
    h.on("manifold:entity/teams#team-of", move |cx, args| {
        log.borrow_mut().push(format!(
            "team-of {} {} {}",
            args[0].i64(),
            args[1].i64(),
            cx.text(args[2], args[3])
        ));
        let rp = args[4].i32() as u32;
        match mine.borrow().first() {
            Some(id) => {
                cx.u8(rp, 1);
                cx.u64(rp + some_at, *id);
            }
            None => cx.u8(rp, 0),
        }
        Ok(vec![])
    });
    let (mine, log) = (Rc::clone(&teams), Rc::clone(&asked));
    h.on("manifold:entity/teams#teams-of-kind", move |cx, args| {
        log.borrow_mut()
            .push(format!("teams-of-kind {}", cx.text(args[2], args[3])));
        let rp = args[4].i32() as u32;
        let bytes: Vec<u8> = mine
            .borrow()
            .iter()
            .flat_map(|id| id.to_le_bytes())
            .collect();
        let at = cx.alloc(&bytes);
        cx.u32(rp, at);
        cx.u32(rp + 4, mine.borrow().len() as u32);
        Ok(vec![])
    });
    let (mine, log) = (Rc::clone(&teams), Rc::clone(&asked));
    h.on("manifold:entity/teams#leave", move |cx, args| {
        log.borrow_mut().push(format!(
            "leave {} {} {}",
            args[0].i64(),
            args[1].i64(),
            args[2].i64()
        ));
        let team = args[0].i64() as u64;
        mine.borrow_mut().retain(|t| *t != team);
        cx.u8(args[3].i32() as u32, 0);
        Ok(vec![])
    });
    let (mine, log) = (Rc::clone(&teams), Rc::clone(&asked));
    h.on("manifold:entity/teams#join", move |cx, args| {
        log.borrow_mut().push(format!("join {}", args[0].i64()));
        let team = args[0].i64() as u64;
        let rp = args[3].i32() as u32;
        if mine.borrow().contains(&team) {
            cx.u8(rp, 1);
            cx.u8(rp + po, other);
            let at = cx.alloc(b"already-member");
            cx.u32(rp + words, at);
            cx.u32(rp + words + 4, 14);
        } else {
            mine.borrow_mut().push(team);
            cx.u8(rp, 0);
        }
        Ok(vec![])
    });
    let log = Rc::clone(&asked);
    h.on("manifold:entity/teams#disband", move |cx, args| {
        log.borrow_mut().push(format!("disband {}", args[0].i64()));
        cx.u8(args[1].i32() as u32, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.m.mem.ensure((3 << 20) + 8);
    run.call(
        "patina.request.Party.shuffle",
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(9),
            Val::I64(1),
            Val::I64(2),
            Val::I32(3 << 20),
            Val::I32(0),
            Val::I32(0),
        ],
    )
    .expect("runs");
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    assert_eq!(
        run.host().parts[&(4, part("party"))],
        Bytes::default().int(1).int(1).int(1).int(1).int(2).done(),
        "{:#?}",
        asked.borrow()
    );
    let asked = asked.borrow().clone();
    assert_eq!(asked[0], "team-of 1 2 game:party", "{asked:#?}");
    assert!(
        asked.contains(&"teams-of-kind game:party".to_string()),
        "{asked:#?}"
    );
    assert!(asked.contains(&"leave 77 1 2".to_string()), "{asked:#?}");
    assert_eq!(
        asked.last().map(String::as_str),
        Some("disband 77"),
        "{asked:#?}"
    );
}

#[test]
fn only_a_team_kind_s_code_changes_a_team_s_members() {
    let (code, words) = refused(
        "component Lobby {
    on request leave(player: Player) {
        if let t = player.team(@game:party) {
            t.leave(player)
        }
    }
}
",
    );
    assert_eq!(code, "P0871", "{words}");
    assert!(
        words.contains("team kind") && words.contains("Lobby"),
        "{words}"
    );
}

// ---- base-lib-4, the engine's E14: a team created from code -----------------------------

/// `world.create_team(Party, in_realm_of: user)`: the engine's `teams.create-team`
/// with the kind's key and the realm the player is in (`realm-of-player`), its new
/// team's lasting id given back [base-lib-4, E14].
#[test]
fn a_team_created_from_code_is_named() {
    let Some(backend) = backend() else { return };
    let b = built(
        "component Party {\n    var made = 0\n    on use(user: Player) {\n        let team = world.create_team(Party, in_realm_of: user) ?? return\n        made += 1\n    }\n}\n",
    );
    assert!(
        b.diagnostics.iter().all(|d| !d.is_error()),
        "{:?}",
        b.diagnostics
    );
    let linked = b.linked.expect("the maker links");
    let decls = declared(&backend, &linked);
    let t = patina_wasm::abi::Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let spaces = format!("manifold:world/world-spaces@{v}");
    let (rpo, _) = t
        .option_payload(&t.result_of(&spaces, "realm-of-player").unwrap())
        .unwrap();
    let po = payload_of(&backend, "manifold:entity/teams", "create-team");
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("party")), default_of(&decls, "party"));
    // The user: player 9's body, the entity (4, 40).
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some((4, 40)),
        }]
    });
    h.on(
        "manifold:world/world-spaces#realm-of-player",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let name = cx.alloc(b"arena");
            cx.u8(rp, 1);
            cx.u32(rp + rpo, name);
            cx.u32(rp + rpo + 4, 5);
            Ok(vec![])
        },
    );
    let log = Rc::clone(&asked);
    h.on("manifold:entity/teams#create-team", move |cx, args| {
        // kinds (a list of one string), realm (tag, pointer, length), return area.
        let pair = cx.bytes(args[0], Val::I32(8));
        let word = |k: usize| i32::from_le_bytes(pair[k..k + 4].try_into().unwrap());
        let kind = cx.text(Val::I32(word(0)), Val::I32(word(4)));
        let realm = cx.text(args[3], args[4]);
        log.borrow_mut()
            .push((kind, args[1].i32(), args[2].i32(), realm));
        let rp = args[5].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + po, 77);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Party", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        asked.borrow().as_slice(),
        [("game:party".to_string(), 1, 1, "arena".to_string())],
        "one kind, the player's realm"
    );
    assert_eq!(run.host().parts[&(2, part("party"))], vec![2], "made: 1");
}

/// `team` in a team kind's own component: the team it is on, its entity's lasting id,
/// which its code joins a player to; elsewhere `team` is no name [base-lib-4; the
/// owner's Sides decision: a team's members have one owner, its kind's component].
#[test]
fn a_team_kinds_component_names_its_own_team() {
    let Some(backend) = backend() else { return };
    let b = built(
        "component Party {\n    var joined = 0\n    on use(user: Player) {\n        team.join(user) ?? return\n        joined += 1\n    }\n}\n",
    );
    assert!(
        b.diagnostics.iter().all(|d| !d.is_error()),
        "{:?}",
        b.diagnostics
    );
    let linked = b.linked.expect("the party links");
    let decls = declared(&backend, &linked);
    let joined = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    h.parts
        .insert((2, part("party")), default_of(&decls, "party"));
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some((4, 40)),
        }]
    });
    let log = Rc::clone(&joined);
    h.on("manifold:entity/teams#join", move |cx, args| {
        log.borrow_mut().push(args[0].i64());
        cx.u8(args[3].i32() as u32, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Party", "use", (2, 20), (4, 40)).unwrap();
    assert_eq!(
        joined.borrow().as_slice(),
        [20],
        "its own team: the entity's lasting id"
    );
    assert_eq!(run.host().parts[&(2, part("party"))], vec![2], "joined: 1");
    // In a component that is no team kind, `team` names nothing.
    let b = built(
        "component Gate {\n    on use(user: Player) {\n        team.join(user) ?? return\n    }\n}\n",
    );
    assert!(
        b.diagnostics.iter().any(|d| d.is_error()),
        "no `team` outside a team kind"
    );
}
