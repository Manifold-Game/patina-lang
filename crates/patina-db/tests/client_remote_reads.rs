//! D3: client code reads a world, realm or experience component's synced vars
//! (`world.Board.wave`), and the synced vars and settings of a component on an entity
//! it holds (`tower.Part.reach`), as this machine holds them. Compiled against
//! Manifold's real host bundle and run on a scripted host. Fails without an engine.
//!
//! - a carrier is found by the engine's `manifold:scope-carrier` marker, whose bytes
//!   begin with the scope's case, through the client's `component-reads`;
//! - another entity's part is read through `component-reads` and decoded into a
//!   frame of the component; a part this machine doesn't hold ends that entity's
//!   run quietly, as `me` before a body does;
//! - a component whose settings client code reads has its settings part sent to
//!   clients;
//! - a var only the server has is P0856, and another entity's function is P0854.

mod review_backend_support;

use std::collections::BTreeMap;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_wasm::abi::Types;
use review_backend_support::*;

const SCOPE: &str = "component Part {
    let reach = 6m
    sync var level = 0
    var secret = 0
}

component Board {
    sync var wave = 0
}

client component Scope {
    var seen = 0m
    var level = 0
    var wave = 0

    on frame {
        wave = world.Board.wave
        level = entity.Part.level
        seen = entity.Part.reach
    }
}
";

const ENTITIES: &str = "manifold:ecs/component-reads#entities";
const READ: &str = "manifold:ecs/component-reads#read";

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

/// What this machine holds, by entity and the part key's end (after the mod's
/// namespace): the carrier 9 (its marker and the board), and entity 4's part and
/// settings. Entity 5 carries the scope and nothing else this machine holds.
fn client(
    backend: &patina_manifold::Backend,
    held: BTreeMap<(u64, String), Vec<u8>>,
    carriers: Vec<u64>,
) -> Scripted {
    let t = Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    let iface = format!("manifold:ecs/component-reads@{v}");
    let mut h = Scripted::new();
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
    let ret = t.result_of(&iface, "entities").unwrap();
    let (epo, _, _) = t.result_payload(&ret).unwrap();
    h.on(ENTITIES, move |cx, args| {
        let key = String::from_utf8(cx.bytes(args[0], args[1])).unwrap();
        assert_eq!(key, "manifold:scope-carrier");
        let rp = args[2].i32() as u32;
        let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
        let p = cx.alloc(&bytes);
        cx.u8(rp, 0);
        cx.u32(rp + epo, p);
        cx.u32(rp + epo + 4, carriers.len() as u32);
        Ok(vec![])
    });
    let ret = t.result_of(&iface, "read").unwrap();
    let (po, ok, _) = t.result_payload(&ret).unwrap();
    let (opt_po, _) = t.option_payload(&ok.unwrap()).unwrap();
    h.on(READ, move |cx, args| {
        let entity = args[0].i64() as u64;
        let key = String::from_utf8(cx.bytes(args[1], args[2])).unwrap();
        let end = key.split_once(':').unwrap().1.to_string();
        let rp = args[3].i32() as u32;
        cx.u8(rp, 0);
        match held.get(&(entity, end)) {
            Some(bytes) => {
                let p = cx.alloc(bytes);
                cx.u8(rp + po, 1);
                cx.u32(rp + po + opt_po, p);
                cx.u32(rp + po + opt_po + 4, bytes.len() as u32);
            }
            None => cx.u8(rp + po, 0),
        }
        Ok(vec![])
    });
    h
}

fn frame(run: &mut Run<'_>) {
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    run.call("patina.export.run_system", &[Val::I32(0), Val::I32(1)])
        .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

fn vars(run: &mut Run<'_>, e: u64) -> Vec<u8> {
    run.host().parts[&(e, part("scope--client"))].clone()
}

#[test]
fn client_code_reads_its_worlds_component_and_another_entitys() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("scope.pta", SCOPE)]));
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    let decls = declared(&backend, &linked);
    assert!(replication(&decls, "part--settings").contains("Replicated"));
    let mut held = BTreeMap::new();
    // A realm's carrier first: the world's is found by its case.
    held.insert((8, "scope-carrier".to_string()), vec![1, 1, b'r']);
    held.insert((9, "scope-carrier".to_string()), vec![0]);
    held.insert(
        (9, "board--public".to_string()),
        Bytes::default().int(7).done(),
    );
    held.insert(
        (4, "part--public".to_string()),
        Bytes::default().int(3).done(),
    );
    held.insert(
        (4, "part--settings".to_string()),
        default_of(&decls, "part--settings"),
    );
    let mut h = client(&backend, held, vec![8, 9]);
    for e in [4, 5] {
        fresh(&mut h, &decls, e, true);
    }
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    assert_eq!(
        vars(&mut run, 4),
        Bytes::default().float(6.0).int(3).int(7).done()
    );
    // Entity 5's part isn't held here: its frame ended at the read, changing
    // nothing, and nothing was reported.
    assert_eq!(
        vars(&mut run, 5),
        Bytes::default().float(0.0).int(0).int(0).done()
    );
    assert!(
        run.m
            .host
            .asked("manifold:core/diagnostics#report")
            .is_empty()
    );
}

/// Before the world's carrier has come, every entity's frame ends at the read.
#[test]
fn no_carrier_yet_ends_the_frame_quietly() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("scope.pta", SCOPE)]));
    let decls = declared(&backend, &linked);
    let mut h = client(&backend, BTreeMap::new(), Vec::new());
    for e in [4, 5] {
        fresh(&mut h, &decls, e, true);
    }
    let mut run = Run::new(&linked, h);
    frame(&mut run);
    for e in [4, 5] {
        assert_eq!(
            vars(&mut run, e),
            Bytes::default().float(0.0).int(0).int(0).done()
        );
    }
}

#[test]
fn what_client_code_cant_read_of_another_entity() {
    let Some(backend) = backend() else { return };
    let cases = [
        ("level = entity.Part.secret", "P0856", "server's"),
        ("level = entity.Part.bump()", "P0854", ""),
    ];
    for (line, code, words) in cases {
        let src = format!(
            "component Part {{
    var secret = 0

    pub fn bump() -> int => 1
}}

client component Scope {{
    var level = 0

    on frame {{
        {line}
    }}
}}
"
        );
        let (got, message) = first_error(&build(&backend, &[("scope.pta", &src)]));
        assert_eq!(got, code, "{line}: {message}");
        assert!(message.contains(words), "{line}: {message}");
    }
}
