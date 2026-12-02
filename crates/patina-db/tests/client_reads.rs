//! D2: client code reads `entity.position`, where the entity is drawn this frame,
//! and the settings of a component it needs. Compiled against Manifold's real host
//! bundle and run on a scripted host. Fails without an engine.
//!
//! - the place is the model's root as `model-pose.frame-of` answers it on a client;
//!   an entity this machine doesn't draw ends its run for the frame quietly, as
//!   `me` before a body does;
//! - a needed component's settings part goes to every machine that sees the entity
//!   when client code reads its settings, and stays the server's when none does;
//! - server code still reads another component's settings only through its
//!   functions (P0213).

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_wasm::abi::Types;
use review_backend_support::*;

const SIGHT: &str = "component Turret {
    let reach = 12m
    let barrel = 3
    sync var mark = 0
}

component Gate {
    let width = 4
    sync var open = false
}

client component Sight {
    needs turret: Turret
    needs gate: Gate
    var high = 0m
    var count = 0

    on frame {
        count = turret.barrel + turret.mark
        if gate.open {
            count += 100
        }
        high = entity.position.y + turret.reach
    }
}
";

fn replication(decls: &patina_host::Value, local: &str) -> String {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return format!("{:?}", at(c, "replication"));
            }
        }
    }
    panic!("no part `{local}`")
}

/// Where entity 4 is drawn; entity 5 is in view with no model.
const DRAWN: [f64; 3] = [1.0, 17.5, 0.25];

#[test]
fn client_code_reads_the_drawn_place_and_a_needs_settings() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("sight.pta", SIGHT)]));
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    let decls = declared(&backend, &linked);
    // Read by client code: on every machine that sees the entity. Not read: the
    // server's.
    assert!(replication(&decls, "turret--settings").contains("Replicated"));
    assert!(replication(&decls, "gate--settings").contains("ServerOnly"));

    let mut h = Scripted::new();
    for e in [4, 5] {
        fresh(&mut h, &decls, e, true);
    }
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let bytes: Vec<u8> = [4u64, 5].iter().flat_map(|e| e.to_le_bytes()).collect();
            let p = cx.alloc(&bytes);
            cx.u32(rp, p);
            cx.u32(rp + 4, 2);
            Ok(vec![])
        },
    );
    let t = Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    let ret = t
        .result_of(&format!("manifold:entity/model-pose@{v}"), "frame-of")
        .unwrap();
    let (po, answer, _) = t.result_payload(&ret).unwrap();
    let (pose_at, _) = t.option_payload(&answer.unwrap()).unwrap();
    let asked: Rc<RefCell<Vec<(i64, i32)>>> = Rc::default();
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/model-pose#frame-of", move |cx, args| {
        seen.borrow_mut().push((args[0].i64(), args[1].i32()));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        let drawn = args[0].i64() == 4;
        cx.u8(rp + po, u8::from(drawn));
        if drawn {
            for (k, x) in DRAWN.iter().enumerate() {
                cx.u64(rp + po + pose_at + 8 * k as u32, x.to_bits());
            }
        }
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();

    let root = t
        .case(
            &t.param_of(
                &format!("manifold:entity/model-pose@{v}"),
                "frame-of",
                "kind",
            )
            .unwrap(),
            "root",
        )
        .unwrap() as i32;
    assert_eq!(asked.borrow().as_slice(), [(4, root), (5, root)]);
    let vars = |run: &mut Run<'_>, e: u64| run.host().parts[&(e, part("sight--client"))].clone();
    assert_eq!(
        vars(&mut run, 4),
        Bytes::default().float(17.5 + 12.0).int(3).done()
    );
    // Not drawn: its frame ended at the read, and changed nothing.
    assert_eq!(vars(&mut run, 5), Bytes::default().float(0.0).int(0).done());
    assert!(
        run.m
            .host
            .asked("manifold:core/diagnostics#report")
            .is_empty(),
        "nothing went wrong"
    );
}

#[test]
fn server_code_still_reads_another_components_settings_through_its_functions() {
    let Some(backend) = backend() else { return };
    let files = [(
        "base.pta",
        "component Turret {
    let reach = 12m
}

component Base {
    needs turret: Turret
    var r = 0m

    on use(other) {
        r = turret.reach
    }
}
",
    )];
    let (code, message) = first_error(&build(&backend, &files));
    assert_eq!(code, "P0213", "{message}");
}
