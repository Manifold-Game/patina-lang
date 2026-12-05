//! A game module holds the script host's nodes without asking (decision-proofs, unit
//! r7/proofs-4, part b): opening worlds, changing teams and sending messages need the
//! engine's `world.manage`, `team.manage` and `message.send`, which every game module
//! holds by default [the script-host-access engine spec, decision 13]. So the build
//! holds none of those calls to `[permissions] uses` (P0445 is for the nodes a call
//! always needs): the engine grants them, or refuses a mod it must, at the call.
//! Without an engine each test passes without building.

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

/// A game mod asking for nothing opens a world, sends a player there and closes it,
/// makes a team and tells a player: none of it is P0445.
#[test]
fn a_game_mod_opens_worlds_makes_teams_and_tells_without_asking() {
    let Some(o) = build(
        "pub component Crew {
    var n = 0
}

component Warden {
    var vault: WorldSpace? = none

    on use(by: Player) {
        by.tell(\"Hello.\")
        let t = world.create_team(Crew) ?? return
        if let w = vault {
            by.send_to(w)
            w.close()
            w.reopen()
        } else {
            vault = realm.open_world(@game:vault)
        }
    }
}
",
        "[package]\nid = \"game\"\nkind = \"game-module\"\n",
    ) else {
        return;
    };
    let errors: Vec<_> = o
        .errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.message))
        .collect();
    assert!(
        errors.iter().all(|(c, _, _)| *c != "P0445"),
        "nothing asked of uses: {errors:#?}"
    );
    assert!(errors.is_empty(), "it builds: {errors:#?}");
}
