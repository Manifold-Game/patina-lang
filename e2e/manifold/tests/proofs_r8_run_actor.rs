//! The run's player across mods and after they leave (r8/run-actor; the owner's Q33
//! and Q34, 2026-12-05) [B6, X4]: a call into another mod's `pub fn` runs under the
//! callee's permissions, and the player whose run it is follows the call, so the
//! callee's edits are checked as that player; a task the callee starts keeps them, and
//! once they have left, its edits are refused as them, never answered as the mod.
//!
//! - `a_callees_edit_acts_as_the_player_whose_run_called_it`: the clerk (no
//!   permissions) calls the mason's `dig`, which breaks a block. Ada may not build: the
//!   edit is refused, though the mason holds `build.edit` itself. Given `build.edit`,
//!   it goes through.
//! - `a_task_the_callee_starts_keeps_the_player_and_is_refused_once_they_left`: the
//!   mason's `dig_later` starts a task that waits a second, then breaks a block: as Ada
//!   while she is here; started again and Ada gone, refused (`actor-unknown`), the
//!   block left.

mod proofs_r7_b_rig;
mod support;

use proofs_r7_b_rig::{Mod, Rig, archetype, rig};

const MASON: &str = "patina-r8-run-actor-mason";
const CLERK: &str = "patina-r8-run-actor-clerk";

const MASON_SCRIPT: &str = "pub component Mason {
    sync var broken = 0
    sync var later = 0

    pub fn dig() {
        world.break_block(entity.position.block.below, drops: false) ?? return
        broken += 1
    }

    pub fn dig_later() {
        start dig_in()
    }

    fn dig_in() {
        wait 1s
        var at = entity.position.block.below.east
        if later > 0 {
            at = entity.position.block.below.west
        }
        world.break_block(at, drops: false) ?? return
        later += 1
    }
}
";

const CLERK_SCRIPT: &str = "component Clerk {
    needs mason: Mason
    sync var asked = 0

    on use(by: Player) {
        asked += 1
        mason.dig()
    }
}

component Starter {
    needs mason: Mason
    sync var asked = 0

    on use(by: Player) {
        asked += 1
        mason.dig_later()
    }
}
";

fn mods() -> [Mod<'static>; 2] {
    [
        Mod {
            id: MASON,
            deps: &[],
            toml: "[permissions]\nuses = [\"build.edit\", \"build.act-as-player\"]\n",
            script: MASON_SCRIPT,
            files: &[],
        },
        Mod {
            id: CLERK,
            deps: &[MASON],
            toml: "",
            script: CLERK_SCRIPT,
            files: &[],
        },
    ]
}

fn things() -> Vec<(String, String)> {
    let mason = [
        "patina-r8-run-actor-mason:mason",
        "patina-r8-run-actor-mason:mason--public",
    ];
    let with = |more: &[&'static str]| {
        let mut v: Vec<&str> = mason.to_vec();
        v.extend_from_slice(more);
        v
    };
    vec![
        archetype(
            "desk",
            &with(&[
                "patina-r8-run-actor-clerk:clerk",
                "patina-r8-run-actor-clerk:clerk--public",
            ]),
        ),
        archetype(
            "post",
            &with(&[
                "patina-r8-run-actor-clerk:starter",
                "patina-r8-run-actor-clerk:starter--public",
            ]),
        ),
    ]
}

/// Ada may build (`build.edit` among her grants) or not (a plain player without it).
fn may_build(r: &mut Rig, edit: bool) {
    use manifold_engine::PermissionLevel;
    use manifold_server_state::connection_permission::ConnectionPermission;
    let peer = r.player.player_id().expect("ada's id");
    let has = r
        .server
        .with_world(move |world| {
            let mut table = world.resource_mut::<ConnectionPermission>();
            let mut grant = table.grant_of(peer).cloned().expect("ada's grant");
            grant.level = PermissionLevel::Player;
            grant.local_host = false;
            grant.grant.retain(|n| n != "build.edit");
            if edit {
                grant.grant.push("build.edit".into());
            }
            table.insert_connection(peer, grant);
            table.has_node(peer, "build.edit")
        })
        .unwrap();
    assert_eq!(has, edit, "ada may build: {edit}");
}

/// Whether the mod `MASON` holds `node` itself.
fn mason_holds(r: &mut Rig, node: &'static str) -> bool {
    r.server
        .with_world(move |world| {
            manifold_server_state::permissions::mod_self_has_node(world, MASON, node)
        })
        .unwrap()
}

/// [Q34, X4, B6] The clerk's `use` is Ada's run; its call into the mason runs as the
/// mason (the clerk lists no permission), and Ada follows it: the mason's edit is
/// checked as her. A plain player is refused, though the mason holds `build.edit`
/// itself; once she may build, the same call breaks the block.
#[test]
fn a_callees_edit_acts_as_the_player_whose_run_called_it() {
    let [mason, clerk] = mods();
    let mut r = rig(&[mason, clerk], &[], &things());
    let desk = r.spawn("desk", 1.0);
    r.ticks(2);
    assert!(mason_holds(&mut r, "build.edit"));
    may_build(&mut r, false);
    r.use_on(desk);
    let problems = r.problems();
    assert_eq!(
        r.ints(desk, &format!("{MASON}:mason--public")),
        [0, 0],
        "refused as Ada"
    );
    assert_eq!(
        r.ints(desk, &format!("{CLERK}:clerk--public")),
        [0],
        "the clerk's run undone with it"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.module == MASON && p.notice().contains("permission")),
        "the mason's edit refused for want of a permission: {problems:#?}"
    );
    may_build(&mut r, true);
    r.use_on(desk);
    assert_eq!(
        r.ints(desk, &format!("{MASON}:mason--public")),
        [1, 0],
        "as Ada, who may build"
    );
    assert_eq!(r.ints(desk, &format!("{CLERK}:clerk--public")), [1]);
    r.server.shutdown().unwrap();
}

/// [Q33, Q34, B6] A task the mason starts in a call Ada's run made keeps her at its
/// stack's bottom: its edit, a second later, acts as her. Started again and Ada gone
/// before it goes on, its edit names her still, the engine refuses it
/// (`actor-unknown`), and it never falls back to the mason's own permissions.
#[test]
fn a_task_the_callee_starts_keeps_the_player_and_is_refused_once_they_left() {
    let [mason, clerk] = mods();
    let mut r = rig(&[mason, clerk], &[], &things());
    let post = r.spawn("post", 1.0);
    r.ticks(2);
    let key = format!("{MASON}:mason--public");
    r.use_on(post);
    r.ticks(40);
    assert_eq!(r.ints(post, &key), [0, 1], "the task's edit, as Ada");
    let before = r.problems().len();

    // Bob stays, so the session runs on; Ada uses the post and leaves at once.
    let mut bob = r.server.join("bob").expect("bob joins");
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 10)
        .unwrap();
    support::use_entity(&mut r.server, r.body, post);
    r.server
        .step_with(&mut [&mut r.player, &mut bob], 1)
        .unwrap();
    let ada = std::mem::replace(&mut r.player, bob);
    ada.leave();
    r.ticks(60);
    let problems = r.problems();
    assert_eq!(
        r.ints(post, &format!("{CLERK}:starter--public")),
        [2],
        "the second use started it"
    );
    assert_eq!(r.ints(post, &key), [0, 1], "refused: the block is left");
    assert!(
        problems.len() > before
            && problems[before..]
                .iter()
                .any(|p| p.module == MASON && p.notice().contains("not connected")),
        "refused as Ada, who has left: {problems:#?}"
    );
    r.server.shutdown().unwrap();
}
