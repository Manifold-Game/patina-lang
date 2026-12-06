//! FL C09: the build holds a mod's calls against its `mod.toml`'s `[permissions] uses`
//! (P0445). A call the host's prelude marks `needs "node"` (with `when param`, only
//! when that argument is given), or a write to a block's properties (`build.state`),
//! is an error at the call when the mod doesn't ask for the node, with the fix that
//! adds it to `mod.toml`. A build with no `mod.toml` is held to nothing. Without an
//! engine each test passes without building (`review_driver_support/engine.rs`).

mod review_sema_support;
use review_sema_support::{Out, assets, backend};

const TOML: &str = "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"entity.others\"]\n";

const SPROUT: &str = r#"Block(
    name: "game:sprout",
    properties: [
        (name: "stage", kind: Int(min: 0, max: 4), default: 0),
    ],
)"#;

/// Build `script` as the mod `game` with `manifest` as its `mod.toml` (none: a script
/// checked on its own), and the sprout block's definition.
fn build(script: &str, manifest: Option<&str>) -> Option<Out> {
    use patina_manifold::{assets as host_assets, block_defs};
    let backend = backend()?;
    let mut db = patina_db::Db::new(backend);
    let mut known = assets();
    known.add_block(
        block_defs::read("assets/blocks/sprout.block.ron", SPROUT).expect("a definition"),
    );
    host_assets::finish(&mut known);
    db.set_assets(known);
    if let Some(m) = manifest {
        db.set_uses(patina_manifold::package::uses_of_mod_toml(m));
        db.set_manifest(Some(m.to_string()));
    }
    db.set_file("scripts/p.pta", script.to_string());
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

/// The errors' codes, lines and messages.
fn said(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.message))
        .collect()
}

const CHEST: &str = "component Chest {
    on use(by: Player) {
        let coins = ItemStack.mint(@base:copper_coin, count: 3, reason: \"chest opened\")
        by.receive(coins)
    }
}
";

#[test]
fn a_mint_without_item_give_is_an_error_whose_fix_asks_for_it() {
    let Some(o) = build(CHEST, Some(TOML)) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.message.as_str()),
        (
            "P0445",
            3,
            "`ItemStack.mint` needs `item.give`, which mod.toml doesn't ask for under `[permissions] uses`"
        )
    );
    assert_eq!(e.fix, "Add item.give to mod.toml");
    // The fix edits mod.toml, not the script.
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0445")
        .unwrap();
    let edit = &d.fixes[0].edits[0];
    assert_eq!(edit.file.as_deref(), Some("mod.toml"));
    let at = edit.range.start as usize;
    let fixed = format!("{}{}{}", &TOML[..at], edit.insert, &TOML[at..]);
    assert_eq!(
        fixed,
        "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"entity.others\", \"item.give\"]\n"
    );
    // And with it the build is clean.
    build(CHEST, Some(&fixed)).expect("an engine").clean();
}

#[test]
fn a_script_with_no_mod_toml_is_held_to_nothing() {
    let Some(o) = build(CHEST, None) else { return };
    o.clean();
}

/// Spawning needs `entity.spawn`, as the engine does of every spawn [the owner's
/// decision, 2026-12-05], and `entity.others` too only with an `owner:`. Each node
/// is said once, at its first call, with the fix that adds it.
#[test]
fn spawning_needs_entity_others_only_with_an_owner() {
    let script = "component Hatchery {
    let chick: Prefab = @game:goblin

    on use(by: Player) {
        let a = world.spawn(chick, at: entity.position)
        let b = world.spawn(chick, at: entity.position, owner: none)
        let c = world.spawn(chick, at: entity.position, owner: by)
    }
}
";
    let toml = "[package]
id = \"game\"
";
    let Some(o) = build(script, Some(toml)) else {
        return;
    };
    assert_eq!(
        said(&o),
        [
            (
                "P0445",
                5,
                "`World.spawn` needs `entity.spawn`, which mod.toml doesn't ask for under `[permissions] uses`".to_string()
            ),
            (
                "P0445",
                7,
                "`World.spawn` with `owner:` needs `entity.others`, which mod.toml doesn't ask for under `[permissions] uses`".to_string()
            )
        ]
    );
    // A mod.toml with no `[permissions]` gets the section.
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0445" && d.message.contains("entity.others"))
        .unwrap();
    assert_eq!(
        d.fixes[0].edits[0].insert,
        "
[permissions]
uses = [\"entity.others\"]
"
    );
    // With `entity.spawn` alone, only the call with an owner is said.
    let spawn_only = "[package]
id = \"game\"

[permissions]
uses = [\"entity.spawn\"]
";
    let o = build(script, Some(spawn_only)).expect("an engine");
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0445", 7));
    assert_eq!(e.fix, "Add entity.others to mod.toml");
    // And with both the build is clean.
    let both = "[package]
id = \"game\"

[permissions]
uses = [\"entity.spawn\", \"entity.others\"]
";
    build(script, Some(both)).expect("an engine").clean();
}

/// `world.spawn` without `entity.spawn` is reported with the fix that adds the node
/// to `mod.toml`'s `uses` [the owner's decision, 2026-12-05].
#[test]
fn spawning_needs_entity_spawn_whose_fix_asks_for_it() {
    let script = "component Nest {
    let egg: Prefab = @game:goblin

    on use(by: Player) {
        let chick = world.spawn(egg, at: entity.position)
    }
}
";
    let Some(o) = build(script, Some(TOML)) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.message.as_str()),
        (
            "P0445",
            5,
            "`World.spawn` needs `entity.spawn`, which mod.toml doesn't ask for under `[permissions] uses`"
        )
    );
    assert_eq!(e.fix, "Add entity.spawn to mod.toml");
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0445")
        .unwrap();
    let edit = &d.fixes[0].edits[0];
    assert_eq!(edit.file.as_deref(), Some("mod.toml"));
    let at = edit.range.start as usize;
    let fixed = format!("{}{}{}", &TOML[..at], edit.insert, &TOML[at..]);
    assert_eq!(
        fixed,
        "[package]
id = \"game\"

[permissions]
uses = [\"entity.others\", \"entity.spawn\"]
"
    );
    build(script, Some(&fixed)).expect("an engine").clean();
}

#[test]
fn a_block_write_needs_build_state() {
    let script = "block Sprout {
    on every 8s {
        block.stage = 1
    }

    on use(player: Player) {
        block.stage = 2
    }
}
";
    let toml = "[package]\nid = \"game\"\n\n[permissions]\n";
    let Some(o) = build(script, Some(toml)) else {
        return;
    };
    // Once for the file, at the first write.
    assert_eq!(
        said(&o),
        [(
            "P0445",
            3,
            "changing a block's properties needs `build.state`, which mod.toml doesn't ask for under `[permissions] uses`".to_string()
        )]
    );
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0445")
        .unwrap();
    assert_eq!(d.fixes[0].edits[0].insert, "uses = [\"build.state\"]\n");
    let asked = "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"build.state\"]\n";
    build(script, Some(asked)).expect("an engine").clean();
}

#[test]
fn taking_and_playing_name_their_nodes() {
    let script = "component Looter {
    on use(by: Player) {
        let s = by.inventory.take(0) ?? return
        by.receive(s)
        entity.play_animation(@game:magpie_tuck)
    }
}
";
    let Some(o) = build(script, Some(TOML)) else {
        return;
    };
    let got: Vec<(&'static str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.code, e.message))
        .collect();
    assert!(
        got.iter()
            .any(|(c, m)| *c == "P0445" && m.starts_with("`Inventory.take` needs `item.edit`")),
        "{got:#?}"
    );
    assert!(
        got.iter().any(|(c, m)| *c == "P0445"
            && m.starts_with("`Entity.play_animation` needs `gameplay.presentation`")),
        "{got:#?}"
    );
}

// ---- An edit a player's run reaches acts as them [B6; r7/run-actor] -----------------
//
// A request's run, a use's, a block's placing, breaking or neighbour's change, and every
// call those make or `start`, edit as the player who caused the run: the mod needs
// `build.act-as-player`, and `build.edit` to lend them for an edit that changes cells.
// Only where code such a run reaches edits: a timer's own edit acts as the mod.

const MASON: &str = "component Mason {
    var count = 0

    on request place(player: Player) {
        let h = entity.position.block
        world.set_block(BlockPos(x: h.x, y: h.y + 5, z: h.z), to: @game:sprout) ?? return
        count = 1
    }

    fn later() {
        wait 1s
        let h = entity.position.block
        world.break_block(BlockPos(x: h.x, y: h.y + 3, z: h.z)) ?? return
    }

    on use(player: Player) {
        start later()
    }

    on every 1s {
        let h = entity.position.block
        world.set_block(BlockPos(x: h.x, y: h.y + 9, z: h.z), to: @game:sprout) ?? return
    }
}
";

#[test]
fn an_edit_a_players_run_reaches_asks_to_act_as_them() {
    let toml = "[package]\nid = \"game\"\n\n[permissions]\n";
    let Some(o) = build(MASON, Some(toml)) else {
        return;
    };
    // Each node once for the file, at the first edit a player's run reaches: the
    // request's own. The started call's needs the same nodes; the timer's none.
    let acting = "`World.set_block` in a run a player caused (a use, a touch, a gift, a press or a request, a call one starts, or a call from another mod's) acts as that player, so it needs";
    assert_eq!(
        said(&o),
        [
            (
                "P0445",
                6,
                format!(
                    "{acting} `build.act-as-player`, which mod.toml doesn't ask for under `[permissions] uses`"
                )
            ),
            (
                "P0445",
                6,
                format!(
                    "{acting} `build.edit`, which mod.toml doesn't ask for under `[permissions] uses`"
                )
            ),
        ]
    );
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0445")
        .unwrap();
    assert_eq!(d.fixes[0].title, "Add build.act-as-player to mod.toml");
    let asked = "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"build.act-as-player\", \"build.edit\"]\n";
    build(MASON, Some(asked)).expect("an engine").clean();
}

#[test]
fn a_call_a_players_run_starts_asks_too_and_a_timers_edit_doesnt() {
    // The request gone: the started call's `break_block` is the first.
    let script = MASON.replace(
        "world.set_block(BlockPos(x: h.x, y: h.y + 5, z: h.z), to: @game:sprout) ?? return",
        "print(\"{h.x}\")",
    );
    let toml = "[package]\nid = \"game\"\n\n[permissions]\nuses = [\"build.edit\"]\n";
    let Some(o) = build(&script, Some(toml)) else {
        return;
    };
    let got = said(&o);
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!((got[0].0, got[0].1), ("P0445", 13));
    assert!(
        got[0]
            .2
            .starts_with("`World.break_block` in a run a player caused")
            && got[0].2.contains("`build.act-as-player`"),
        "{got:#?}"
    );
    // Only the timer edits: it acts as the mod, and needs neither node.
    let timer = "component Mason {
    on every 1s {
        let h = entity.position.block
        world.set_block(BlockPos(x: h.x, y: h.y + 9, z: h.z), to: @game:sprout) ?? return
    }
}
";
    build(timer, Some("[package]\nid = \"game\"\n\n[permissions]\n"))
        .expect("an engine")
        .clean();
}
