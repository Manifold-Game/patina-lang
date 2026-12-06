//! A struct's `acts` function another mod calls (r9/calls; the owner's Q34 and Q38,
//! 2026-12-05) [X4, B6]: a trait function marked `acts`, offered by a struct a
//! dependent's data file holds, called by the mod that declares the trait. It runs in
//! the struct's own mod, under that mod's permissions, as every call into another
//! mod's function does, and the player whose run it is follows the call: its edit is
//! checked as them.
//!
//! - `a_struct_acts_function_another_mod_calls_acts_as_the_player_under_its_own_permissions`:
//!   the foreman (`patina-r9-calls`, no permissions) calls `work` on each job's tool;
//!   the spade's mod (`patina-r9-calls-spade`) holds `build.edit` and
//!   `build.act-as-player`, and its job's tool is its own `Spade`, which breaks the
//!   block under the foreman. Ada may not build: the edit is refused, in the spade's
//!   mod, though that mod may build itself, and the foreman's run is undone. Given
//!   `build.edit`, it goes through, though the foreman's mod holds no permission.

mod proofs_r7_b_rig;
mod support;

use proofs_r7_b_rig::{Mod, Rig, archetype, rig};

const CALLS: &str = "patina-r9-calls";
const SPADE: &str = "patina-r9-calls-spade";

/// The calling mod: the trait, a kind of data whose field is it, and the foreman that
/// calls each job's tool when Ada uses it. Its own `Hands` offers the trait too, as
/// base-quests' `CoinReward` offers `QuestReward`: a trait no struct of the mod or its
/// dependencies offers is a thing found in the world, not a value a field holds
/// (lang-core-4). No job holds `Hands`.
const CALLS_SCRIPT: &str = "pub trait Tool {
    fn work(at: BlockPos) -> int acts
}

pub struct Hands: Tool {
    strength: int = 0

    fn work(at: BlockPos) -> int acts {
        return strength
    }
}

pub data Job in \"jobs/\"

pub struct Job {
    id: string
    tool: Tool
}

component Foreman {
    sync var asked = 0
    sync var broke = 0

    on use(by: Player) {
        asked += 1
        for j in data.all(Job) {
            broke += j.tool.work(entity.position.block.below)
        }
    }
}
";

/// The spade's mod: a struct offering the foreman's trait, whose `acts` function
/// breaks a block.
const SPADE_SCRIPT: &str = "pub struct Spade: Tool {
    strength: int = 1

    fn work(at: BlockPos) -> int acts {
        world.break_block(at, drops: false) ?? return 0
        return strength
    }
}
";

const JOB: &str = "Job(id: \"patina-r9-calls-spade:dig\", tool: Spade(strength: 1))\n";

fn mods() -> [Mod<'static>; 2] {
    [
        Mod {
            id: CALLS,
            deps: &[],
            toml: "",
            script: CALLS_SCRIPT,
            files: &[],
        },
        Mod {
            id: SPADE,
            deps: &[CALLS],
            toml: "[permissions]\nuses = [\"build.edit\", \"build.act-as-player\"]\n",
            script: SPADE_SCRIPT,
            files: &[("data/jobs/dig.ron", JOB)],
        },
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

/// Whether the mod `id` holds `node` itself.
fn holds(r: &mut Rig, id: &'static str, node: &'static str) -> bool {
    r.server
        .with_world(move |world| {
            manifold_server_state::permissions::mod_self_has_node(world, id, node)
        })
        .unwrap()
}

/// [Q34, Q38, X4, B6] The foreman's `use` is Ada's run; the spade's `work`, a struct's
/// `acts` function the foreman calls through the host, runs in the spade's mod, under
/// its permissions, and Ada follows the call: the spade's edit is checked as her. A
/// plain player is refused (the problem the spade's mod's, though it holds
/// `build.edit` itself), the foreman's run undone with it. Once she may build, the same
/// call breaks the block, though the foreman's mod holds no permission at all.
#[test]
fn a_struct_acts_function_another_mod_calls_acts_as_the_player_under_its_own_permissions() {
    let mut r = rig(
        &mods(),
        &[],
        &[archetype(
            "yard",
            &["patina-r9-calls:foreman", "patina-r9-calls:foreman--public"],
        )],
    );
    let yard = r.spawn("yard", 1.0);
    r.ticks(2);
    assert!(
        holds(&mut r, SPADE, "build.edit"),
        "the spade's mod may build"
    );
    assert!(
        !holds(&mut r, CALLS, "build.edit"),
        "the foreman's mod may not"
    );
    let key = format!("{CALLS}:foreman--public");

    may_build(&mut r, false);
    r.use_on(yard);
    let problems = r.problems();
    assert_eq!(
        r.ints(yard, &key),
        [0, 0],
        "refused as Ada, the foreman's run undone: {problems:#?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.module == SPADE && p.notice().contains("permission")),
        "the spade's edit refused in its own mod for want of a permission: {problems:#?}"
    );

    may_build(&mut r, true);
    let before = r.problems().len();
    r.use_on(yard);
    let problems = r.problems();
    assert_eq!(
        r.ints(yard, &key),
        [1, 1],
        "as Ada, who may build, under the spade's mod's permissions: {problems:#?}"
    );
    assert_eq!(
        problems.len(),
        before,
        "nothing more went wrong: {problems:#?}"
    );
    r.server.shutdown().unwrap();
}
