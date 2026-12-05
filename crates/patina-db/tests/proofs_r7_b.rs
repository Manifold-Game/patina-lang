//! The script host's nodes are a game module's without asking, and any other mod's only
//! by `uses` (decision-proofs, unit r7/proofs-4, part b): opening worlds, setting the
//! time, changing teams and sending messages need the engine's `world.manage`,
//! `world.set-time`, `team.manage` and `message.send`, which every game module holds
//! by default [the script-host-access engine spec, decision 13]. So a game module's
//! build asks none of them of `[permissions] uses`, and another kind of mod's asks each
//! one its calls always need (P0445). A `mod.toml` naming no kind is a game module, as
//! the engine reads it. Without an engine each test passes without building.

mod review_sema_support;
use review_sema_support::{Out, assets, backend};

fn build(script: &str, manifest: &str) -> Option<Out> {
    let backend = backend()?;
    let mut db = patina_db::Db::new(backend);
    let mut known = assets();
    known.add("world_kind", "game:vault");
    known.add("team_kind", "game:crew");
    patina_manifold::assets::finish(&mut known);
    db.set_assets(known);
    db.set_uses(patina_manifold::package::uses_of_mod_toml(manifest));
    db.set_manifest(Some(manifest.to_string()));
    db.set_file("scripts/p.pta", script.to_string());
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

const SCRIPT: &str = "pub component Crew {
    var n = 0
}

component Warden {
    var vault: WorldSpace? = none

    on use(by: Player) {
        by.tell(\"Hello.\")
        let t = world.create_team(Crew) ?? return
        world.clock.set(.noon)
        if let w = vault {
            by.send_to(w)
            w.close()
            w.reopen()
        } else {
            vault = realm.open_world(@game:vault)
        }
    }
}
";

fn errors_of(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.message))
        .collect()
}

/// A game mod asking for nothing opens a world, sends a player there and closes it,
/// sets the time, makes a team and tells a player: none of it is P0445. Nor when its
/// `mod.toml` names no kind (the engine's default kind).
#[test]
fn a_game_mod_opens_worlds_makes_teams_and_tells_without_asking() {
    for manifest in [
        "[package]\nid = \"game\"\nkind = \"game-module\"\n",
        "[package]\nid = \"game\"\n",
    ] {
        let Some(o) = build(SCRIPT, manifest) else {
            return;
        };
        let errors = errors_of(&o);
        assert!(errors.is_empty(), "it builds, asking nothing: {errors:#?}");
    }
}

/// A mod of another kind is asked, at the first call needing each, for `world.manage`
/// (`send_to`, `close`, `reopen`, `open_world`) and `world.set-time` (`clock.set`); a
/// team and a message are the engine's to refuse at the call. Listing them, it builds.
#[test]
fn another_kind_of_mod_lists_world_manage_and_world_set_time() {
    for kind in ["client-plugin", "data-pack"] {
        let Some(o) = build(
            SCRIPT,
            &format!("[package]\nid = \"game\"\nkind = \"{kind}\"\n"),
        ) else {
            return;
        };
        let errors = errors_of(&o);
        let asked: Vec<(&str, u32)> = errors
            .iter()
            .filter(|(c, _, _)| *c == "P0445")
            .map(|(_, line, m)| {
                let node = if m.contains("`world.manage`") {
                    "world.manage"
                } else if m.contains("`world.set-time`") {
                    "world.set-time"
                } else {
                    "other"
                };
                (node, *line)
            })
            .collect();
        assert_eq!(
            asked,
            [("world.set-time", 11), ("world.manage", 13)],
            "{kind}: {errors:#?}"
        );

        let Some(o) = build(
            SCRIPT,
            &format!(
                "[package]\nid = \"game\"\nkind = \"{kind}\"\n\n[permissions]\nuses = [\"world.manage\", \"world.set-time\"]\n"
            ),
        ) else {
            return;
        };
        let errors = errors_of(&o);
        assert!(
            errors.iter().all(|(c, _, _)| *c != "P0445"),
            "{kind} listing them: {errors:#?}"
        );
    }
}
