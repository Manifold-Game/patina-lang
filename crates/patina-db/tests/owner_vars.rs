//! Client code reads a `sync(owner)` var of a component it needs (the owner's rule,
//! 2026-11-24): a value can be private to its owner and still be read by that
//! owner's own client code. Compiled through every stage against Manifold's real
//! host bundle and run on a scripted host (`patina_interp::scripted`). Fails without
//! an engine.
//!
//! - on a machine that has the owner's part (the engine sends an `Owner` part to the
//!   client controlling the entity, and to no other), a frame draws from the var and
//!   a client `on press` reads it;
//! - on a machine without the part the read ends that entity's frame, or that
//!   handler: what it drew before the read is dropped, its vars stay as they were,
//!   no problem is logged, and the other entities of the frame draw;
//! - code that tests `entity != me` first never reaches the read on another
//!   machine, so its frame runs whole there;
//! - a mod that reads no owner's var has no function for it;
//! - a var only the server has is still P0856, a write to a need's var is still
//!   refused, and a `sync(viewers)` var, which only the players with a screen open
//!   on the entity have, is P0856 too.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use patina_db::Db;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use patina_sema::Assets;
use review_backend_support::*;

const READ: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource";
const QUERY: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities";
const DRAW: &str = "manifold:render/world-overlay#draw-frame";
const REPORT: &str = "manifold:core/diagnostics#report";

/// The test mod's one action: a button client code hears.
const ACTIONS: &str = r#"[
    (key: "game:zoom", kind: Button, scope: Local),
]"#;

fn input_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/actions.ron", ACTIONS);
    a
}

/// What every machine has of a wallet (`mark`), and what only its owner's has.
const WALLET: &str = "component Wallet {
    var secret = 1
    sync var mark: Vec3? = none
    sync(owner) var goal: Vec3? = none
    sync(owner) var picked = 0
}
";

/// A frame that draws what every machine has, then reads what only the owner's has.
const BUILDER: &str = "client component Builder {
    needs wallet: Wallet
    var seen = 0
    var presses = 0

    on frame {
        seen += 1
        if let m = wallet.mark {
            draw.line(from: m, to: m)
        }
        if let p = wallet.goal {
            draw.line(from: p, to: p)
        }
    }

    on press(@game:zoom) {
        presses = 100 + wallet.picked
    }
}
";

/// The same, said outright: only the owner's machine goes on to the read.
const GUARDED: &str = "client component Builder {
    needs wallet: Wallet
    var seen = 0

    on frame {
        if let m = wallet.mark {
            draw.line(from: m, to: m)
        }
        if entity != me {
            seen = 1
            return
        }
        seen = 2 + own()
    }

    fn own() -> int {
        if let p = wallet.goal {
            draw.line(from: p, to: p)
        }
        return wallet.picked
    }
}
";

fn source(client: &str) -> String {
    format!(
        "{WALLET}
{client}"
    )
}

/// `manifold:local_player`: the body 4, a lasting id, the connection 9.
fn local_player() -> Vec<u8> {
    let mut b = Vec::new();
    varint(4, &mut b);
    b.extend([7u8; 16]);
    varint(9, &mut b);
    b
}

/// `manifold:action_catalog_view`: the one key, at handle 0.
fn catalog() -> Vec<u8> {
    let key = "game:zoom";
    let mut b = Vec::new();
    varint(1, &mut b);
    varint(key.len() as u64, &mut b);
    b.extend(key.as_bytes());
    b
}

/// `manifold:action_states_view`: the tick, the held, pressed and released bits
/// (each a list of bytes, a bit per handle), no press counts, no values.
fn states(tick: u64, pressed: u8) -> Vec<u8> {
    let mut b = Vec::new();
    varint(tick, &mut b);
    for bits in [pressed, pressed, 0] {
        varint(1, &mut b);
        b.push(bits);
    }
    varint(0, &mut b);
    varint(0, &mut b);
    b
}

/// A wallet's part that every machine has: `mark` at a place.
fn public(mark: [f64; 3]) -> Vec<u8> {
    let mut b = Bytes::default().byte(1);
    for x in mark {
        b = b.float(x);
    }
    b.done()
}

/// A wallet's part that only its owner's machine has: `goal` at a place, `picked`.
fn owners(goal: [f64; 3], picked: i64) -> Vec<u8> {
    let mut b = Bytes::default().byte(1);
    for x in goal {
        b = b.float(x);
    }
    b.int(picked).done()
}

/// What a machine has of a wallet's entity: the place of its `mark`, and its
/// owner's part when this machine is its owner's.
type Seen = (u64, [f64; 3], Option<([f64; 3], i64)>);

/// A player's machine (its own body is entity 4) started with the mod, seeing
/// `bodies`; the frames drawn. No answer is given for a problem's report: a run
/// that reports one fails the test.
fn machine<'m>(
    backend: &Backend,
    linked: &'m patina_manifold::Linked,
    bodies: &[Seen],
    pressed: u8,
) -> (Run<'m>, Rc<RefCell<Vec<Vec<u8>>>>) {
    let decls = declared(backend, linked);
    let res = &backend.bundle.description.resources;
    let (me_id, catalog_id, states_id) = (
        res["local_player"].type_id,
        res["action_catalog"].type_id,
        res["action_states"].type_id,
    );
    let mut h = Scripted::new();
    for (e, mark, own) in bodies {
        fresh(&mut h, &decls, *e, true);
        h.parts.insert((*e, part("wallet--public")), public(*mark));
        match own {
            Some((goal, picked)) => {
                h.parts
                    .insert((*e, part("wallet--owner")), owners(*goal, *picked));
            }
            // Another player's: this machine was never sent the part.
            None => {
                h.parts.remove(&(*e, part("wallet--owner")));
            }
        }
    }
    h.on(READ, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let id = args[1].i64() as u64;
        let bytes = match id {
            _ if id == me_id => local_player(),
            _ if id == catalog_id => catalog(),
            _ if id == states_id => states(1, pressed),
            other => panic!("read resource {other}"),
        };
        cx.list_at(rp, 1, 4, &bytes);
        Ok(vec![])
    });
    let carriers: Vec<u64> = bodies.iter().map(|b| b.0).collect();
    h.on(QUERY, move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
        let p = cx.alloc(&bytes);
        cx.u32(rp, p);
        cx.u32(rp + 4, carriers.len() as u32);
        Ok(vec![])
    });
    let drawn: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let into = Rc::clone(&drawn);
    h.on(DRAW, move |cx, args| {
        into.borrow_mut().push(cx.bytes(args[0], args[1]));
        ok(cx, args)
    });
    let mut run = Run::new(linked, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    (run, drawn)
}

/// One run of the client system named `name`, and the engine's drop of the call's
/// heap after.
fn system(backend: &Backend, linked: &patina_manifold::Linked, run: &mut Run<'_>, name: &str) {
    let decls = declared(backend, linked);
    let k = items(at(&decls, "client"))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .position(|s| text(at(s, "name")) == name)
        .unwrap_or_else(|| panic!("no client system `{name}`"));
    run.call(
        "patina.export.run_system",
        &[Val::I32(k as i32), Val::I32(1)],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

fn idx(backend: &Backend, ty: &str, name: &str) -> u8 {
    backend.bundle.schemas.variant(ty, name).unwrap().index as u8
}

/// A line from `p` to `p` in the fixed style, as the engine's `FrameShape` reads it.
fn dot(backend: &Backend, p: [f64; 3]) -> Vec<u8> {
    let mut out = vec![idx(backend, "FrameShape", "Line")];
    for _ in 0..2 {
        out.push(idx(backend, "FramePoint", "At"));
        for x in p {
            out.extend(x.to_le_bytes());
        }
    }
    out.push(idx(backend, "Color", "Srgba8"));
    out.extend([0xc8, 0x9b, 0x5a, 0xff, 0]);
    out.extend(2.0f32.to_le_bytes());
    out.push(idx(backend, "DepthMode", "Occluded"));
    out
}

/// One frame's call: the count, then each dot.
fn frame_of(backend: &Backend, dots: &[[f64; 3]]) -> Vec<u8> {
    let mut out = vec![dots.len() as u8];
    for p in dots {
        out.extend(dot(backend, *p));
    }
    out
}

/// The builder's vars on `entity`, as client code left them.
fn vars(run: &mut Run<'_>, entity: u64) -> Vec<u8> {
    run.host().parts[&(entity, part("builder--client"))].clone()
}

const OWNERS_FN: &str = "patina.client.owners.0";

const M4: [f64; 3] = [1.0, 2.0, 3.0];
const G4: [f64; 3] = [10.0, 20.0, 30.0];
const M5: [f64; 3] = [4.0, 5.0, 6.0];
const M6: [f64; 3] = [7.0, 8.0, 9.0];
const G6: [f64; 3] = [70.0, 80.0, 90.0];

// ---- A frame ---------------------------------------------------------------------------

/// Three wallets in view. This machine has the owner's part of the first and the
/// third, and not of the second: the first and third draw from it; the second's
/// frame ends at the read, so the dot it drew before is dropped and its var stays,
/// and nothing is logged.
#[test]
fn a_frame_reads_the_owner_s_var_where_the_machine_has_it() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("wallet.pta", &source(BUILDER))],
        input_assets(),
    ));
    assert!(linked.pir.function(OWNERS_FN).is_some());
    let bodies = [
        (4, M4, Some((G4, 0))),
        (5, M5, None),
        (6, M6, Some((G6, 0))),
    ];
    let (mut run, drawn) = machine(&backend, &linked, &bodies, 0);
    system(&backend, &linked, &mut run, "patina_frame");
    assert_eq!(*drawn.borrow(), [frame_of(&backend, &[M4, G4, M6, G6])]);
    let ran = Bytes::default().int(1).int(0).done();
    let ended = Bytes::default().int(0).int(0).done();
    assert_eq!(vars(&mut run, 4), ran);
    assert_eq!(vars(&mut run, 5), ended, "its frame changed nothing");
    assert_eq!(vars(&mut run, 6), ran, "the entity after it ran whole");
    assert!(run.m.host.asked(REPORT).is_empty(), "nothing went wrong");
}

/// A machine that has no wallet's owner's part draws nothing, and makes no call to
/// draw.
#[test]
fn a_machine_without_the_part_draws_nothing_for_the_entity() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("wallet.pta", &source(BUILDER))],
        input_assets(),
    ));
    let (mut run, drawn) = machine(&backend, &linked, &[(4, M4, None), (5, M5, None)], 0);
    system(&backend, &linked, &mut run, "patina_frame");
    assert!(drawn.borrow().is_empty(), "{:?}", drawn.borrow());
    for e in [4, 5] {
        assert_eq!(vars(&mut run, e), Bytes::default().int(0).int(0).done());
    }
    assert!(run.m.host.asked(REPORT).is_empty());
}

// ---- A press ---------------------------------------------------------------------------

/// This machine's press, on its own body: the handler reads what the body's owner
/// has. Without the part the handler ends there.
#[test]
fn a_press_reads_the_owner_s_var() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("wallet.pta", &source(BUILDER))],
        input_assets(),
    ));
    let (mut run, _) = machine(&backend, &linked, &[(4, M4, Some((G4, 7)))], 1);
    system(&backend, &linked, &mut run, "patina_input");
    assert_eq!(vars(&mut run, 4), Bytes::default().int(0).int(107).done());
    assert!(run.m.host.asked(REPORT).is_empty());

    let (mut run, _) = machine(&backend, &linked, &[(4, M4, None)], 1);
    system(&backend, &linked, &mut run, "patina_input");
    assert_eq!(vars(&mut run, 4), Bytes::default().int(0).int(0).done());
    assert!(run.m.host.asked(REPORT).is_empty());
}

// ---- `if entity != me { return }` first ------------------------------------------------

/// Code that leaves before the read on any body but this machine's own runs whole
/// there: its dot is drawn and its var set. On its own body it reads the var, in the
/// handler's function too.
#[test]
fn the_explicit_test_keeps_the_frame_on_other_machines() {
    let Some(backend) = backend() else { return };
    let linked = linked(build_with(
        &backend,
        &[("wallet.pta", &source(GUARDED))],
        input_assets(),
    ));
    let bodies = [(4, M4, Some((G4, 3))), (5, M5, None)];
    let (mut run, drawn) = machine(&backend, &linked, &bodies, 0);
    system(&backend, &linked, &mut run, "patina_frame");
    assert_eq!(*drawn.borrow(), [frame_of(&backend, &[M4, G4, M5])]);
    assert_eq!(vars(&mut run, 4), Bytes::default().int(5).done());
    assert_eq!(vars(&mut run, 5), Bytes::default().int(1).done());
    assert!(run.m.host.asked(REPORT).is_empty());

    // Its own body before the part has come: the read in the function ends the
    // frame, as it does anywhere.
    let (mut run, drawn) = machine(&backend, &linked, &[(4, M4, None)], 0);
    system(&backend, &linked, &mut run, "patina_frame");
    assert!(drawn.borrow().is_empty());
    assert_eq!(vars(&mut run, 4), Bytes::default().int(0).done());
    assert!(run.m.host.asked(REPORT).is_empty());
}

// ---- What a mod pays, and what is still refused ----------------------------------------

/// A mod whose client code reads only what every machine has asks nothing about
/// the owner's part.
#[test]
fn a_mod_that_reads_no_owner_s_var_has_no_function_for_it() {
    let Some(backend) = backend() else { return };
    let plain = "client component Builder {
    needs wallet: Wallet

    on frame {
        if let m = wallet.mark {
            draw.line(from: m, to: m)
        }
    }
}
";
    let linked = linked(build(&backend, &[("wallet.pta", &source(plain))]));
    assert!(linked.pir.function(OWNERS_FN).is_none());
}

/// A mod of one script: every error's code and the text it is at.
fn errors(backend: &Arc<Backend>, text: &str) -> Vec<(String, String)> {
    let mut d = Db::new(Arc::clone(backend));
    d.set_assets(assets());
    d.set_file("scripts/probe.pta", text.to_string());
    let b = d.build("game", &Default::default());
    b.diagnostics
        .iter()
        .filter(|x| x.is_error())
        .map(|x| {
            let t = d.file(&x.file).unwrap();
            (
                x.code.to_string(),
                t[x.range.start as usize..x.range.end as usize].to_string(),
            )
        })
        .collect()
}

fn reading(decl: &str, read: &str) -> String {
    format!(
        "component Wallet {{
    {decl}
}}

client component Builder {{
    needs wallet: Wallet

    on frame {{
        {read}
    }}
}}
"
    )
}

#[test]
fn an_owner_s_var_is_read_and_the_rest_is_still_refused() {
    let Some(backend) = backend() else { return };
    let got = |decl: &str, read: &str| errors(&backend, &reading(decl, read));
    assert_eq!(
        got("sync(owner) var picked = 0", "let n = wallet.picked"),
        []
    );
    // A var only the server has.
    assert_eq!(
        got("var picked = 0", "let n = wallet.picked"),
        [("P0856".to_string(), "picked".to_string())]
    );
    // Client code still changes nothing of what it needs.
    assert_eq!(
        got("sync(owner) var picked = 0", "wallet.picked = 1"),
        [("P0850".to_string(), "picked".to_string())]
    );
    // A `sync(viewers)` var reaches only the players with a screen open on the
    // entity [C4]: client code can't count on having it.
    assert_eq!(
        got("sync(viewers) var picked = 0", "let n = wallet.picked"),
        [("P0856".to_string(), "picked".to_string())]
    );
}
