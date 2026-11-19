//! Rung 14's bytes (`specs/rung-14.md`, section 4): what the first and a further use
//! of each new thing of client code adds to a shipped mod (a component without its
//! names). Printed as a table for the report, and held to the gates ([`GATES`]).
//! The compiler's output is the same whichever profile the compiler is built at.

mod review_sema_support;

use review_sema_support::*;

const HOOK: &str = "component Hook {
    sync var at: Vec3? = none
}
";

/// The mod: the hook, and `clients` after it.
fn module(clients: &str) -> String {
    format!("{HOOK}{clients}")
}

/// A client component `name` needing the hook, whose `on frame` (with `params`)
/// runs `body` inside `if let p = hook.at`.
fn look(name: &str, params: &str, body: &str) -> String {
    format!(
        "\nclient component {name} {{\n    needs hook: Hook\n\n    on frame{params} {{\n        if let p = hook.at {{\n{body}        }}\n    }}\n}}\n"
    )
}

/// A built mod's bytes: shipped (without the two names sections).
fn shipped_files(files: &[(&str, &str)]) -> i64 {
    use wasmparser::{Parser, Payload};
    let o = build(files).expect("an engine");
    o.clean();
    let linked = o.build.linked.as_ref().expect("it links");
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

fn shipped(text: &str) -> i64 {
    shipped_files(&[("scripts/p.pta", text)])
}

/// The gates (measured + 10%, rounded down): each thing's first use and a further
/// one, in bytes of a shipped mod, at most. Beside each, what it measured when the
/// gates were asserted (engine `07155eef37`).
const GATES: &[(&str, i64, i64)] = &[
    // 2,554 / 567. Rung 15: a mod with no system exports no `plugin-systems`, so the
    // first client system brings it (1,715 before, gate 1,886). Re-set by the
    // orchestrator, 2026-11-18: attribution moved, no total grew.
    (
        "the client half (a client component, its `on frame`)",
        2_809,
        623,
    ),
    // 407 / 28
    ("`draw.rope`", 447, 30),
    // 396 / 19: from perf-opt-1 the empty `on frame` it is measured against drops
    // its unread position (the optimiser), which the line reads (356 before; both
    // smaller).
    ("`draw.line`", 436, 20),
    // 405 / 28
    ("`draw.ring`", 445, 30),
    // 40 / -4: a socket end, over a place end (the engine finds the socket when it
    // draws; the call passes the entity alone)
    ("`entity.socket` (in a rope)", 44, 0),
    // 879 / 31: `model-pose#frame-of`, its answer read, the root and then the origin
    // where the model has no such socket (engine `58f1705998`)
    ("`entity.socket` as a value", 966, 34),
    // 424 / 0. N06 (batch A, 2026-11-19): a frame system that reads `dt` claims
    // `frame-clock`, 50 bytes (374 before; gate 411).
    ("`dt`", 466, 0),
    // 3,656 (18,530 without the rope, 22,186 with it). Rung 15: the grapple alone
    // declares no system, so it lost `plugin-systems` (667 bytes) and the rope's
    // client system brings it back (2,989 and 19,197 before, gate 3,287). Re-set by the
    // orchestrator, 2026-11-18: attribution moved, no total grew.
    ("the grapple's mod with its rope", 4_021, 0),
];

#[test]
fn what_each_new_thing_of_client_code_costs_in_bytes() {
    let bare = shipped(&module(""));
    let empty = |name: &str| look(name, "", "");
    let one = shipped(&module(&empty("Look")));
    let two = shipped(&module(&format!("{}{}", empty("Look"), empty("Glow"))));

    let rope = "            draw.rope(from: p, to: p, sag: 0.1)\n";
    let line = "            draw.line(from: p, to: p)\n";
    let ring = "            draw.ring(at: p, normal: p, radius: 1m)\n";
    let socket = "            draw.rope(from: entity.socket(@base:hand_r), to: p, sag: 0.1)\n";
    let drawn = |body: &str| shipped(&module(&look("Look", "", body)));
    let rope1 = drawn(rope);
    let rope2 = drawn(&format!("{rope}{rope}"));
    let line1 = drawn(line);
    let line2 = drawn(&format!("{line}{line}"));
    let ring1 = drawn(ring);
    let ring2 = drawn(&format!("{ring}{ring}"));
    let socket1 = drawn(socket);
    let socket2 = drawn(&format!("{socket}{socket}"));
    // A socket used as a value: the pose drawn this frame (`model-pose#frame-of`).
    let valued = |s: &str| {
        format!(
            "            let {s} = entity.socket(@base:hand_r)\n            draw.rope(from: {s}, to: p, sag: 0.1)\n"
        )
    };
    let valued1 = drawn(&valued("s"));
    let valued2 = drawn(&format!("{}{}", valued("s"), valued("t")));
    let timed = shipped(&module(&look(
        "Look",
        "(dt: time)",
        "            draw.ring(at: p, normal: p, radius: 60m/s * dt)\n",
    )));

    let mut folder: Vec<(String, String)> = vec![
        (
            "scripts/grapple.pta".into(),
            read("examples/scripts/08-grapple/grapple.pta"),
        ),
        (
            "scripts/pull.pta".into(),
            read("tests/mods/patina-grapple/scripts/pull.pta"),
        ),
        (
            "scripts/cooldown.pta".into(),
            read("tests/mods/patina-grapple/scripts/cooldown.pta"),
        ),
    ];
    let without = folder.clone();
    folder.push((
        "scripts/grapple_rope.pta".into(),
        read("examples/scripts/08-grapple/grapple_rope.pta"),
    ));
    let files = |f: &[(String, String)]| -> i64 {
        let refs: Vec<(&str, &str)> = f.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
        shipped_files(&refs)
    };
    let grapple = files(&without);
    let grapple_rope = files(&folder);

    let rows: Vec<(&str, i64, i64)> = vec![
        (
            "the client half (a client component, its `on frame`)",
            one - bare,
            two - one,
        ),
        ("`draw.rope`", rope1 - one, rope2 - rope1),
        ("`draw.line`", line1 - one, line2 - line1),
        ("`draw.ring`", ring1 - one, ring2 - ring1),
        (
            "`entity.socket` (in a rope)",
            socket1 - rope1,
            socket2 - socket1 - (rope2 - rope1),
        ),
        (
            "`entity.socket` as a value",
            valued1 - rope1,
            valued2 - valued1 - (rope2 - rope1),
        ),
        ("`dt`", timed - ring1, 0),
        ("the grapple's mod with its rope", grapple_rope - grapple, 0),
    ];
    println!("| What | First use | A further use |");
    println!("|---|---|---|");
    for (what, first, further) in &rows {
        println!("| {what} | {first} | {further} |");
    }
    println!("the grapple's mod, shipped: {grapple} without the rope, {grapple_rope} with it");
    for (what, first, further) in GATES {
        let (_, f, g) = rows.iter().find(|(w, ..)| w == what).expect("a row");
        assert!(f <= first, "{what}: first use {f} over its gate {first}");
        assert!(
            g <= further,
            "{what}: a further use {g} over its gate {further}"
        );
    }
}
