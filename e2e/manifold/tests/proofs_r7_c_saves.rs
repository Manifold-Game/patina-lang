//! Decided rules of saved state across versions and of a removed mod that only a
//! running engine shows (decision-proofs, unit r7/proofs-4, fork C), on mods each
//! test writes (`patina-r7-proofs-4-c…`):
//!
//! - `a_removed_mods_things_stay_offline_and_come_back` [X7]: the keeper's mod adds
//!   its component to the players' pack's saved holder and has a block in the world
//!   and a paused call, and ada holds three of its pebbles. Removed, the world loads
//!   without it: the block is the unknown placeholder keeping its name; the holder
//!   loads without the keeper's component, which stays an offline record beside it
//!   (owner, 2026-12-05: only the removed mod's component is kept offline, never the
//!   whole entity), and the start report names it under the mod; the paused call is
//!   kept and nothing runs it; ada's pebbles are placeholders, none of them a pebble.
//!   Put back, the block, the same holder with its component's values, the pebbles
//!   and the paused call are as they were, and the call carries on.
//! - `newer_saves_stay_offline_in_an_older_release` [O5]: a world saved by release
//!   0.2.0, whose jar has a var more, opened by release 0.1.0: the jar's copy is
//!   newer than that release, so the jar stays offline, unchanged, and the engine
//!   says so; 0.2.0 reads it back as it was.
//! - `a_block_property_whose_range_narrows_clamps` [O5]: a sprout saved at age 9 under
//!   `0..15`, opened under `0..7`, is a sprout at age 7.
//! - `the_engines_publish_refuses_a_draft_component` [D09, the engine's E1]: a
//!   development build declares its component's shape a draft, and the engine's
//!   packer refuses it in words; the release's build it takes.

mod proofs_r7_c_rig;
mod support;

use std::sync::Arc;

use manifold_world::chunk::BlockPos;
use manifold_world::{BlockRegistry, WorldSpaceId};
use proofs_r7_c_rig::{PLAYERS, a_mod, boot, build, players, serve};
use support::write;

const KEEPER: &str = "patina-r7-proofs-4-c6";

const KEEPER_SRC: &str = "component Keeper {
    sync var n = 0
    sync var woke = 0

    on use(user: Entity) {
        n += 1
        start later()
    }

    fn later() {
        wait 5s
        woke += 1
    }
}
";

const PEBBLE: &str = "patina-r7-proofs-4-c6:pebble";

/// How many items of `kind` ada's bag holds.
fn holds(w: &mut proofs_r7_c_rig::World, kind: &'static str) -> u64 {
    let body = w.body;
    w.server
        .with_world(move |world| {
            manifold_server_state::items::query::count_on(
                world,
                manifold_ecs::Entity::from_bits(body).unwrap(),
                kind,
                &manifold_item::ops::SectionSel::All,
            )
        })
        .unwrap()
        .unwrap_or(0)
}

/// What the server reported offline when it started.
fn offline_report(
    w: &mut proofs_r7_c_rig::World,
) -> manifold_server_state::offline_report::OfflineReport {
    w.server
        .with_world(|world| {
            world
                .contains_resource::<manifold_server_state::offline_report::OfflineReport>()
                .then(|| {
                    world
                        .resource::<manifold_server_state::offline_report::OfflineReport>()
                        .clone()
                })
        })
        .unwrap()
        .expect("the start report")
}

/// The original name the unknown placeholder at `pos` keeps, if it is one.
fn unknown_name(w: &mut proofs_r7_c_rig::World, pos: [i32; 3]) -> Option<String> {
    w.server
        .read_world(move |world| {
            let spaces = world.resource::<manifold_world::WorldSpaces>();
            spaces
                .space(WorldSpaceId::DEFAULT)?
                .get_attributed(BlockPos::new(pos[0], pos[1], pos[2]))?
                .unknown_name()
                .map(str::to_string)
        })
        .unwrap()
}

#[test]
fn a_removed_mods_things_stay_offline_and_come_back() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    let keeper = tmp.path().join(KEEPER);
    a_mod(&keeper, KEEPER, "0.1.0", "", KEEPER_SRC, true);
    write(
        &keeper,
        "assets/blocks/stone.ron",
        &format!(
            "Block(name: \"{KEEPER}:stone\", is_solid: true, render_pass: Opaque,
    textures: All(\"{KEEPER}:block/stone\"))
"
        ),
    );
    write(
        &keeper,
        "data/declarations/blocks.ron",
        "[\"blocks/stone.ron\"]\n",
    );
    write(
        &keeper,
        "data/items/pebble.ron",
        &format!(
            "[\n    ItemKind(id: \"{PEBBLE}\", components: {{ \"manifold:max_stack\": 64 }}),\n]\n"
        ),
    );
    // Its component on the players' pack's holder: the pack names none of it.
    write(
        &keeper,
        "data/archetypes/holder.update.ron",
        &format!(
            "[
    Patch(target: \"{PLAYERS}:holder\", optional: true, ops: [
        Merge(path: [\"components\"], value: {{
            \"{KEEPER}:keeper\": (),
            \"{KEEPER}:keeper--public\": (),
        }}),
    ]),
]
"
        ),
    );
    build(&keeper, &[]);
    let players = players(tmp.path(), &[]);
    let public = format!("{KEEPER}:keeper--public");
    let stone = format!("{KEEPER}:stone");

    // With the mod: a used holder (n 1, its call waiting 5 s) and a stone.
    let mut w = serve(
        boot(&[&keeper], &players).expect("the mods boot"),
        Some(&saves),
        PLAYERS,
    );
    let holder = w.spawn(&format!("{PLAYERS}:holder"), 1.0);
    w.use_on(holder);
    assert_eq!(w.ints(holder, &public), Some(vec![1, 0]));
    let id = support::durable(&mut w.server, holder);
    let pos = [
        w.at.x.floor() as i32 + 3,
        w.at.y.floor() as i32,
        w.at.z.floor() as i32,
    ];
    w.server.set_block(pos, &stone).unwrap();
    w.step(2);
    assert_eq!(
        w.server.block_at(pos).unwrap().as_deref(),
        Some(stone.as_str())
    );
    let paused: Vec<u64> = support::tasks(&mut w.server, KEEPER)
        .into_iter()
        .map(|(_, r)| r.id)
        .collect();
    assert_eq!(paused.len(), 1, "its call waits");
    w.server
        .with_world(move |world| manifold_server_state::items::probe::give(world, "ada", PEBBLE, 3))
        .unwrap()
        .expect("ada is given three pebbles");
    w.step(2);
    assert_eq!(holds(&mut w, PEBBLE), 3);
    w.no_problems();
    w.stop();

    // Removed: the world loads; its things are offline and untouched.
    let mut w = serve(
        boot(&[], &players).expect("the pack boots alone"),
        Some(&saves),
        PLAYERS,
    );
    // The holder loads without the keeper's component, which stays an offline
    // record beside it [X7], and the start report names it under the mod.
    let away = w
        .by_id(id)
        .expect("the holder loads without the removed mod's component");
    assert_eq!(w.ints(away, &public), None, "its component is kept offline");
    let report = offline_report(&mut w);
    let things = report
        .mods
        .get(KEEPER)
        .unwrap_or_else(|| panic!("the keeper's things are reported: {report:#?}"));
    assert!(
        things
            .components
            .keys()
            .any(|k| k.starts_with(&format!("{KEEPER}:keeper"))),
        "{report:#?}"
    );
    assert_eq!(things.paused_calls, 1, "{report:#?}");
    let name = unknown_name(&mut w, pos);
    assert!(
        name.as_deref().is_some_and(|n| n.contains(&stone)),
        "the stone is the unknown placeholder, its name kept: {name:?} ({:?})",
        w.server.block_at(pos)
    );
    // Ada's pebbles are of a kind no loaded mod declares: placeholders, none of
    // them a pebble.
    assert_eq!(holds(&mut w, PEBBLE), 0, "no pebble kind is known");
    // Its paused call is kept, and nothing runs it: the holder stays as it is.
    w.play(8.0);
    let kept: Vec<u64> = support::tasks(&mut w.server, KEEPER)
        .into_iter()
        .map(|(_, r)| r.id)
        .collect();
    assert_eq!(kept, paused, "the call is kept, not run");
    assert_eq!(w.ints(away, &public), None);
    w.stop();

    // Put back: everything as it was, and the call carries on.
    let mut w = serve(
        boot(&[&keeper], &players).expect("the mods boot again"),
        Some(&saves),
        PLAYERS,
    );
    let holder = w.by_id(id).expect("the same holder loads");
    assert_eq!(
        w.server.block_at(pos).unwrap().as_deref(),
        Some(stone.as_str())
    );
    assert_eq!(
        holds(&mut w, PEBBLE),
        3,
        "ada's pebbles are back in her bag"
    );
    let now = w.ints(holder, &public);
    assert!(
        now == Some(vec![1, 0]) || now == Some(vec![1, 1]),
        "its values back: {now:?}"
    );
    w.play(6.0);
    assert_eq!(
        w.ints(holder, &public),
        Some(vec![1, 1]),
        "its paused call carried on"
    );
    assert!(support::tasks(&mut w.server, KEEPER).is_empty());
    w.no_problems();
    w.stop();
}

const JARS: &str = "patina-r7-proofs-4-c7";

#[test]
fn newer_saves_stay_offline_in_an_older_release() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    let older = tmp.path().join("older").join(JARS);
    a_mod(
        &older,
        JARS,
        "0.1.0",
        "",
        "component Jar {
    sync var n = 0

    on use(user: Entity) {
        n += 5
    }
}
",
        false,
    );
    write(
        &older,
        "data/archetypes/jar.ron",
        &format!(
            "Archetype(id: \"{JARS}:jar\", persistence: Saved,
    components: {{
        \"manifold-sim:position\": (),
        \"{JARS}:jar\": (),
        \"{JARS}:jar--public\": (),
    }})
"
        ),
    );
    support::Session::open(&older, &[])
        .release()
        .unwrap_or_else(|e| panic!("0.1.0 is released: {e:#?}"));
    // 0.2.0: the jar gains a var.
    let newer = tmp.path().join("newer").join(JARS);
    support::copy_tree(&older, &newer);
    let toml = std::fs::read_to_string(newer.join("mod.toml")).unwrap();
    write(&newer, "mod.toml", &toml.replace("0.1.0", "0.2.0"));
    let src = std::fs::read_to_string(newer.join("scripts/main.pta")).unwrap();
    write(
        &newer,
        "scripts/main.pta",
        &src.replace(
            "    sync var n = 0\n",
            "    sync var n = 0\n    sync var m = 7\n",
        ),
    );
    support::Session::open(&newer, &[])
        .release()
        .unwrap_or_else(|e| panic!("0.2.0 is released: {e:#?}"));
    let players = players(tmp.path(), &[]);
    let public = format!("{JARS}:jar--public");

    let mut w = serve(boot(&[&newer], &players).unwrap(), Some(&saves), PLAYERS);
    let jar = w.spawn(&format!("{JARS}:jar"), 1.0);
    w.use_on(jar);
    assert_eq!(w.ints(jar, &public), Some(vec![5, 7]));
    let id = support::durable(&mut w.server, jar);
    w.no_problems();
    w.stop();

    // The older release: the jar's copy is newer than it, and stays offline.
    let mut w = serve(boot(&[&older], &players).unwrap(), Some(&saves), PLAYERS);
    assert_eq!(w.by_id_within(id, 120), None, "the jar is kept offline");
    let warnings = w.warnings();
    assert!(
        warnings.iter().any(|l| l.contains("retained offline")
            && l.contains(&format!(
                "incompatible component {public} version 2 (loaded 1): newer than this build; kept unchanged"
            ))),
        "it says so: {warnings:#?}"
    );
    w.play(1.0);
    w.stop();

    // 0.2.0 again: the copy is as it saved it.
    let mut w = serve(boot(&[&newer], &players).unwrap(), Some(&saves), PLAYERS);
    let jar = w.by_id(id).expect("the jar loads");
    assert_eq!(w.ints(jar, &public), Some(vec![5, 7]), "unchanged");
    w.no_problems();
    w.stop();
}

const SPROUTS: &str = "patina-r7-proofs-4-c8";

fn sprouts(dir: &std::path::Path, max: u32) {
    a_mod(dir, SPROUTS, "0.1.0", "", "", true);
    write(
        dir,
        "assets/blocks/sprout.ron",
        &format!(
            "Block(name: \"{SPROUTS}:sprout\", is_solid: true, render_pass: Opaque,
    textures: All(\"{SPROUTS}:block/sprout\"),
    properties: [
        (name: \"age\", kind: Int(min: 0, max: {max}), default: 0),
    ],
)
"
        ),
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        "[\"blocks/sprout.ron\"]\n",
    );
}

/// The cell at `pos`'s type and its `age`.
fn sprout_at(w: &mut proofs_r7_c_rig::World, pos: [i32; 3]) -> (Option<String>, Option<String>) {
    let name = w.server.block_at(pos).unwrap();
    let age = w
        .server
        .with_world(move |world| {
            let registry = {
                let resources = world.resources_ref();
                Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
            };
            let value = manifold_server_state::script_edit::block_at(
                world,
                WorldSpaceId::DEFAULT,
                BlockPos::new(pos[0], pos[1], pos[2]),
            )?;
            registry.prop_text(value, "age")
        })
        .unwrap();
    (name, age)
}

#[test]
fn a_block_property_whose_range_narrows_clamps() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let saves = tmp.path().join("saves");
    let pack = tmp.path().join(SPROUTS);
    sprouts(&pack, 15);
    let players = players(tmp.path(), &[]);
    let sprout = format!("{SPROUTS}:sprout");

    let mut w = serve(boot(&[&pack], &players).unwrap(), Some(&saves), PLAYERS);
    let pos = [
        w.at.x.floor() as i32 + 3,
        w.at.y.floor() as i32,
        w.at.z.floor() as i32,
    ];
    let state = format!("{sprout}{{age=9}}");
    w.server
        .with_world(move |world| {
            let registry = {
                let resources = world.resources_ref();
                Arc::clone(&*resources.get::<Arc<BlockRegistry>>())
            };
            let (value, _) = registry
                .lookup_state(&state)
                .unwrap_or_else(|| panic!("`{state}` is a state"));
            manifold_server_state::apply_dev_input(
                world,
                &manifold_server_state::DevInput::SetBlock {
                    space: WorldSpaceId::DEFAULT,
                    pos: BlockPos::new(pos[0], pos[1], pos[2]),
                    block: value.raw(),
                },
            );
        })
        .unwrap();
    w.step(2);
    assert_eq!(
        sprout_at(&mut w, pos),
        (Some(sprout.clone()), Some("9".into()))
    );
    w.stop();

    // Its range narrows to 0..7: the saved 9 clamps to 7.
    sprouts(&pack, 7);
    let mut w = serve(boot(&[&pack], &players).unwrap(), Some(&saves), PLAYERS);
    assert_eq!(
        sprout_at(&mut w, pos),
        (Some(sprout), Some("7".into())),
        "clamped, not reset"
    );
    w.stop();
}

const DRAFTS: &str = "patina-r7-proofs-4-c9";

#[test]
fn the_engines_publish_refuses_a_draft_component() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(DRAFTS);
    a_mod(
        &dir,
        DRAFTS,
        "0.1.0",
        "",
        "component Jar {\n    sync var n = 0\n}\n",
        false,
    );
    let publish = |component: &std::path::Path| {
        cargo_mod::publish::publish_component(&cargo_mod::publish::PublishInput {
            manifest: &dir.join("mod.toml"),
            component,
            out: Some(&tmp.path().join("out.mod")),
            provenance: None,
            assets_validated: true,
            allow_uncompared: false,
            deps: &[],
        })
        .map(|_| ())
        .map_err(|e| format!("{e:#}"))
    };
    // A development build: its component declares the jar's shape a draft.
    let mut session = build(&dir, &[]);
    let refused = publish(&session.component()).expect_err("a draft is refused");
    assert!(
        refused.contains(&format!("mod '{DRAFTS}' declares the persist version of"))
            && refused.contains("as a development draft"),
        "in words: {refused}"
    );
    // The release's build declares none, and the packer takes it.
    session
        .release()
        .unwrap_or_else(|e| panic!("released: {e:#?}"));
    let taken = publish(&session.component());
    assert!(
        !taken.as_ref().is_err_and(|e| e.contains("draft")),
        "the release is no draft: {taken:?}"
    );
    assert!(taken.is_ok(), "{taken:?}");
}
