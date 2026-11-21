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
    let toml = "[package]\nid = \"game\"\n";
    let Some(o) = build(script, Some(toml)) else {
        return;
    };
    assert_eq!(
        said(&o),
        [(
            "P0445",
            7,
            "`World.spawn` with `owner:` needs `entity.others`, which mod.toml doesn't ask for under `[permissions] uses`".to_string()
        )]
    );
    // A mod.toml with no `[permissions]` gets the section.
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == "P0445")
        .unwrap();
    assert_eq!(
        d.fixes[0].edits[0].insert,
        "\n[permissions]\nuses = [\"entity.others\"]\n"
    );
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
