//! P5, the rest of a trace (dec:1906-1912): a `Hit`'s `normal` and `block`, and an
//! aim's trace as a swept sphere (`shape: .sphere(r)`). The engine's `entity.trace`
//! already answers each hit's normal and block cell (`TraceHitWire`) and takes a
//! radius (`TraceSpecWire.radius`); these read them. Each mod is built from strings
//! through every stage against Manifold's real host bundle, and its linked module run
//! on a scripted host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// Entity rows as `entity.read-entities` gives them: each handle, id and place.
fn rows(rows: &[(u64, u64, [f64; 3])]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    for (handle, id, at) in rows {
        out.extend_from_slice(&handle.to_le_bytes());
        out.extend_from_slice(&id.to_le_bytes());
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

/// One `TraceHitWire`, as postcard writes it, in a list of one.
fn one_hit(
    point: [f64; 3],
    normal: [f32; 3],
    distance: f32,
    block: Option<([i32; 3], u32)>,
    entity: Option<(u64, u64)>,
    region: Option<&str>,
) -> Vec<u8> {
    let mut hit = vec![1u8];
    for c in point {
        hit.extend_from_slice(&c.to_le_bytes());
    }
    for c in normal {
        hit.extend_from_slice(&c.to_le_bytes());
    }
    hit.extend_from_slice(&distance.to_le_bytes());
    match block {
        None => hit.push(0),
        Some((cell, value)) => {
            hit.push(1);
            for c in cell {
                varint(zigzag(i64::from(c)), &mut hit);
            }
            varint(u64::from(value), &mut hit);
        }
    }
    match entity {
        None => hit.push(0),
        Some((handle, id)) => {
            hit.push(1);
            varint(handle, &mut hit);
            varint(id, &mut hit);
        }
    }
    // The region's key, as the engine names it since the owner's decision 6.
    match region {
        None => hit.push(0),
        Some(r) => {
            hit.push(1);
            varint(r.len() as u64, &mut hit);
            hit.extend_from_slice(r.as_bytes());
        }
    }
    hit
}

// ---- `Hit.normal` and `Hit.block` ---------------------------------------------------

const TRACER: &str = "component Tracer {
    var up = 0.0
    var east = 0.0
    var cell = 0
    var blocks = 0
    var entities = 0

    on use(other) {
        let from = entity.position
        if let h = world.trace(from: from, to: from + 10m * .down) {
            up = h.normal.y / 1m
            east = h.normal.x / 1m
            if let b = h.block {
                cell = b.x * 10000 + b.y * 100 + b.z
                blocks += 1
            }
            if let e = h.entity {
                entities += 1
            }
        }
    }
}
";

/// `Tracer` used once, its entity at (1, 70, 2), the host's trace answering `hit`
/// (the list's bytes): the component's part after.
fn traced(hit: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", TRACER)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert(
        (4, part("tracer")),
        Bytes::default()
            .float(0.0)
            .float(0.0)
            .int(0)
            .int(0)
            .int(0)
            .done(),
    );
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.list_at(rp, 0, 4, &rows(&[(4, 40, [1.0, 70.0, 2.0])]));
        Ok(vec![])
    });
    h.on("manifold:entity/entity#trace", move |cx, args| {
        let rp = args[10].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, &hit);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Tracer", "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part("tracer"))].clone()
}

#[test]
fn a_block_hit_reads_its_normal_and_its_cell() {
    let part = traced(one_hit(
        [1.0, 69.0, 2.0],
        [0.0, 1.0, 0.0],
        1.0,
        Some(([1, 69, -2], 7)),
        None,
        None,
    ));
    assert_eq!(
        part,
        Bytes::default()
            .float(1.0)
            .float(0.0)
            .int(10000 + 6900 - 2)
            .int(1)
            .int(0)
            .done()
    );
}

/// An entity hit has no block; what follows the block in the engine's answer (the
/// entity, its region) is still read in its place.
#[test]
fn an_entity_hit_has_no_block() {
    let part = traced(one_hit(
        [1.0, 66.0, 2.0],
        [-1.0, 0.0, 0.0],
        4.0,
        None,
        Some((9, 900)),
        Some("game:head"),
    ));
    assert_eq!(
        part,
        Bytes::default()
            .float(0.0)
            .float(-1.0)
            .int(0)
            .int(0)
            .int(1)
            .done()
    );
}

/// Predicted code reads a hit's normal and block outside `server { }`: both
/// machines have them alike, as they have its point. Client code's `camera.trace`
/// gives neither (tier 1: its hit is the point, the distance and the entity), so
/// client code reading them is refused (P0854), as any server member is.
#[test]
fn predicted_code_reads_them_and_client_code_is_refused() {
    let backend = backend().expect("an engine");
    let b = build(
        &backend,
        &[(
            "mod.pta",
            "component Hook {
    sync var up = 0.0
    sync var cells = 0

    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        up = hit.normal.y / 1m
        if let b = hit.block { cells += b.y }
    }
}
",
        )],
    );
    assert!(
        !b.diagnostics.iter().any(|d| d.is_error()),
        "{:?}",
        b.diagnostics
    );
    for (read, name) in [("hit.normal", "normal"), ("hit.block", "block")] {
        let src = format!(
            "component Hook {{
    sync var at: Vec3? = none
}}

client component Sight {{
    needs hook: Hook

    on frame {{
        if let hit = camera.trace(toward: camera.forward, within: 60m) {{
            let seen = {read}
            draw.line(from: hit.point, to: camera.position)
        }}
    }}
}}
"
        );
        let b = build(&backend, &[("mod.pta", &src)]);
        let d = b
            .diagnostics
            .iter()
            .find(|d| d.is_error())
            .unwrap_or_else(|| panic!("{read}: an error wanted"));
        assert_eq!(d.code, "P0854", "{read}: {d:?}");
        let help = d.help.as_deref().unwrap_or_default();
        assert!(
            help.contains(&format!("`{name}` is the server's")),
            "{read}: {d:?}"
        );
    }
}

// ---- `Hit.region` [P5; the owner's decision 6, 2026-12-04] ----------------------------

const REGIONS: &str = "component Aimer {
    var heads = 0
    var others = 0
    var none_seen = 0

    on use(other) {
        let from = entity.position
        if let h = world.trace(from: from, to: from + 10m * .north) {
            if let r = h.region {
                if r == @game:head { heads += 1 } else { others += 1 }
            } else {
                none_seen += 1
            }
        }
    }
}
";

/// The test catalog, and the hit regions a skeleton profile of the mod declares.
fn regions() -> patina_sema::Assets {
    let mut a = assets();
    patina_manifold::assets::add_hit_regions(
        &mut a,
        "(roles: [], regions: [(\"head\", \"game:head\"), (\"hips\", \"game:torso\")])",
    );
    a
}

/// `Aimer` used once, the host's trace answering `hit`: its part after.
fn aimed(hit: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(&backend, &[("mod.pta", REGIONS)], regions()));
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert(
        (4, part("aimer")),
        Bytes::default().int(0).int(0).int(0).done(),
    );
    h.on("manifold:entity/entity#read-entities", |cx, args| {
        let rp = args[3].i32() as u32;
        cx.list_at(rp, 0, 4, &rows(&[(4, 40, [1.0, 70.0, 2.0])]));
        Ok(vec![])
    });
    h.on("manifold:entity/entity#trace", move |cx, args| {
        let rp = args[10].i32() as u32;
        cx.u8(rp, 0);
        cx.list_at(rp + 4, 1, 4, &hit);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Aimer", "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part("aimer"))].clone()
}

/// A hit names the region of the rig it landed on by its key: `@game:head` is the
/// head, another key another region, and a block (or a body with no hit volumes)
/// has none.
#[test]
fn a_hit_names_its_region_by_key() {
    let head = one_hit(
        [1.0, 70.0, -2.0],
        [0.0, 0.0, 1.0],
        4.0,
        None,
        Some((9, 900)),
        Some("game:head"),
    );
    assert_eq!(aimed(head), Bytes::default().int(1).int(0).int(0).done());
    let torso = one_hit(
        [1.0, 69.0, -2.0],
        [0.0, 0.0, 1.0],
        4.0,
        None,
        Some((9, 900)),
        Some("game:torso"),
    );
    assert_eq!(aimed(torso), Bytes::default().int(0).int(1).int(0).done());
    let block = one_hit(
        [1.0, 70.0, -8.0],
        [0.0, 0.0, 1.0],
        10.0,
        Some(([1, 70, -9], 7)),
        None,
        None,
    );
    assert_eq!(aimed(block), Bytes::default().int(0).int(0).int(1).done());
}

/// Predicted code reads a hit's region outside `server { }`, as its normal: both
/// machines name it alike. A key that is no hit region is refused, and client code's
/// `camera.trace` has none to read (P0854).
#[test]
fn predicted_code_reads_a_region_and_client_code_is_refused() {
    let backend = backend().expect("an engine");
    let b = build_with(
        &backend,
        &[(
            "mod.pta",
            "component Hook {
    sync var heads = 0

    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 20m, hits: .entities) ?? return
        if hit.region == @game:head { heads += 1 }
    }
}
",
        )],
        regions(),
    );
    assert!(
        !b.diagnostics.iter().any(|d| d.is_error()),
        "{:?}",
        b.diagnostics
    );
    let b = build_with(
        &backend,
        &[(
            "mod.pta",
            "component Hook {
    sync var heads = 0

    on use(other) {
        if let hit = world.trace(from: entity.position, to: entity.position + 5m * .down) {
            if hit.region == @game:knee { heads += 1 }
        }
    }
}
",
        )],
        regions(),
    );
    assert_eq!(first_error(&b).0, "P0601", "{:?}", b.diagnostics);
    let src = "component Hook {
    sync var at: Vec3? = none
}

client component Sight {
    needs hook: Hook

    on frame {
        if let hit = camera.trace(toward: camera.forward, within: 60m) {
            let seen = hit.region
            draw.line(from: hit.point, to: camera.position)
        }
    }
}
";
    let b = build_with(&backend, &[("mod.pta", src)], regions());
    assert_eq!(first_error(&b).0, "P0854", "{:?}", b.diagnostics);
}

// ---- `shape: .sphere(r)` -------------------------------------------------------------

const PRESSER: u64 = 7;

/// The spec a predicted run of `call` (an aim's trace) gave the engine, on the server.
fn spec_of(call: &str) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let src = format!(
        "component Hook {{
    sync var casts = 0

    predicted on press(@game:grapple) {{
        let hit = {call} ?? return
        casts += 1
    }}
}}
"
    );
    let linked = linked(build(&backend, &[("mod.pta", &src)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts.insert((PRESSER, part("hook")), vec![]);
    h.parts.insert(
        (PRESSER, part("hook--public")),
        Bytes::default().int(0).done(),
    );
    let asked: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let seen = Rc::clone(&asked);
    h.on("manifold:entity/entity#trace", move |cx, args| {
        let n = args.len();
        let (sp, sn) = (args[n - 3].i32() as u32, args[n - 2].i32() as u32);
        seen.borrow_mut()
            .push(cx.mem.read(sp, sn).unwrap().to_vec());
        let rp = args[n - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 4, 0);
        Ok(vec![])
    });
    h.on("manifold:entity/entity#ref-of", |cx, args| {
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, 1);
        cx.u64(rp + 16, args[0].i64() as u64);
        cx.u64(rp + 24, 70);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.predicted("Hook.press@game:grapple", PRESSER, Trigger::Press)
        .unwrap();
    let asked = asked.borrow().clone();
    assert_eq!(asked.len(), 1, "{call}");
    asked[0].clone()
}

/// TraceSpecWire: what it may hit, the radius as an `f32`, the nearest one.
fn spec(hits: u8, radius: f32) -> Vec<u8> {
    let mut v = vec![hits];
    v.extend_from_slice(&radius.to_le_bytes());
    v.push(1);
    v
}

#[test]
fn an_aim_traces_a_ray_unless_it_is_given_a_sphere() {
    assert_eq!(
        spec_of("entity.aim.trace(within: 20m, hits: .blocks)"),
        spec(1, 0.0)
    );
    assert_eq!(
        spec_of("entity.aim.trace(within: 20m, hits: .blocks, shape: .ray)"),
        spec(1, 0.0)
    );
    assert_eq!(
        spec_of("entity.aim.trace(within: 20m, hits: .entities, shape: .sphere(0.5m))"),
        spec(2, 0.5)
    );
    assert_eq!(
        spec_of("entity.aim.trace(within: 20m, hits: .anything, shape: .sphere(radius: 2m))"),
        spec(0, 2.0)
    );
}

/// The end-to-end test's mod (`tests/mods/patina-traces`, run by
/// `e2e/manifold/tests/traces.rs`) builds, its keys as this crate's catalog has them.
#[test]
fn the_end_to_end_caster_builds() {
    let backend = backend().expect("an engine");
    let src = read("tests/mods/patina-traces/scripts/caster.pta")
        .replace("@patina-traces:cast", "@game:cast")
        .replace("@patina-traces:probe", "@game:grapple");
    let b = build(&backend, &[("caster.pta", &src)]);
    assert!(
        !b.diagnostics.iter().any(|d| d.is_error()),
        "{:?}",
        b.diagnostics
    );
}
