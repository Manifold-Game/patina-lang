use super::*;

fn ok(src: &str) {
    let parse = parse_file(src);
    if let Some(e) = parse.errors.first() {
        panic!("{:?}: {}\n{src}", e.range, e.message);
    }
}

#[test]
fn door() {
    ok(
        "component LockedDoor {\n    needs hinge: Hinge\n    let key = @base:brass_key\n\n    on use(player: Player) {\n        if player.inventory.has(key) { hinge.toggle() } else { player.tell(\"It's locked.\") }\n    }\n}\n",
    );
}

#[test]
fn units_and_ranges() {
    ok(
        "component T {\n    let swing = 90deg\n    let speed = 18m/s\n    let density: 0.0..0.2 = 0.02\n    let size: 0..100 step 5 = 20\n    on every ~8min { wait 0.6s }\n}\n",
    );
}

#[test]
fn method_chain_and_match_arms() {
    ok(
        "gizmo for Hinge {\n    on draw(selected: bool) {\n        handle.arc(around: p, axis: .up)\n            .drag(sets: open_angle)\n        match phase {\n            .waiting => go()\n            .playing => stop()\n            else => {}\n        }\n    }\n}\n",
    );
}

fn bad(src: &str) {
    assert!(
        !parse_file(src).errors.is_empty(),
        "should not parse:\n{src}"
    );
}

#[test]
fn rejected_syntax_is_refused() {
    bad("def on_use(player):\n    pass\n"); // Python style
    bad("component C {\n    on use() {\n        for (i = 0; i < 3; i += 1) { }\n    }\n}\n"); // C-style for
    bad("component C {\n    let = 5\n}\n");
    bad("component C {\n    on use() { let x = 8 min }\n}\n"); // units are glued
    bad("component C {\n    on use() { x++ }\n}\n"); // no ++ [C6]
    bad("component C {\n    on use() { … }\n}\n"); // … only in design fragments
}
