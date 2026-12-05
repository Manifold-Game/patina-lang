//! Decided rules of editor code only a running server with Enki shows (decision-proofs,
//! unit r7/proofs-4, fork D), on rung 16's brush mod (`enki_support`): a stroke sent as
//! Enki's client half sends one, on its `brush` channel, Enki's replies read as the
//! player's client receives them (engine E4).
//!
//! - `a_stroke_needs_enki_use`: a player without `enki.use` sends a stroke: nothing
//!   answers it and nothing is written; granted the node, the same stroke commits.
//! - `editor_code_runs_only_for_a_player_with_the_editor_permission`: a brush whose
//!   code faults at every target, stroked by a player without `enki.use`, never runs
//!   (no fault is reported); the player given `enki.use`, and still without Enki's
//!   `enki.editor`, strokes again and the code runs, faulting at its line.
//! - `a_protection_refuses_a_stroke_and_a_commit_is_in_the_change_log`: a protection
//!   over the dab refuses the stroke as an edit is refused (`Protected`, its words),
//!   writing nothing; out of it, the stroke commits as one transaction acting as the
//!   player, and every cell it changed is in the world's change log.
//! - `a_stroke_naming_an_unregistered_block_is_refused`: a brush whose code names a
//!   block the server has no registration for is refused before it runs
//!   (`UnknownNamedBlock`), writing nothing.

mod enki_support;
mod support;

use enki::protocol::{
    BrushBegin, BrushMsg, EditMsg, PROTOCOL, Rejection, ScriptReject, ScriptReply,
};
use enki_brush_api::OptionValues;
use enki_support::{BLOCKS, MOD, PLAYERS, Rig, TREES};
use manifold_mod_test::{ModTest, ServeOptions};

/// The rung 16 nodes the rig grants, less `enki.use`: and `enki.editor` never.
const BUILD: [&str; 2] = ["build.edit", "build.load-chunks"];

/// Rung 16's rig, the brush mod built with `granite.pta` beside its brushes (a brush
/// whose code names `base:granite`, a block the session's blocks pack lacks, listed in
/// `assets.txt` as a block another mod declares), the player holding `grant`.
fn rig_holding(grant: &[&str]) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let blocks = tmp.path().join(BLOCKS);
    enki_support::blocks_pack(&blocks);
    let players = tmp.path().join(PLAYERS);
    support::player_pack(&players, PLAYERS, &[], true);
    let brushes = tmp.path().join(MOD);
    enki_support::brush_mod(&brushes, &blocks);
    let assets = std::fs::read_to_string(brushes.join("assets.txt")).unwrap();
    support::write(
        &brushes,
        "assets.txt",
        &format!("{assets}block base:granite\n"),
    );
    support::write(
        &brushes,
        "scripts/granite.pta",
        "brush Granite {
    fn cell(at: BlockPos, now: Block) -> Block? {
        if now == @manifold:air { return none }
        return @base:granite
    }
}
",
    );
    let mut session = support::Session::open(&brushes, &[blocks.clone()]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the brush mod builds with granite: {e:#?}"));
    let trees = tmp.path().join(TREES);
    enki_support::trees_pack(&trees);
    let enki = enki_support::built_enki();
    let booted = ModTest::at(&enki)
        .with_dev_mod(&brushes)
        .with_dev_mod(&blocks)
        .with_dev_mod(&trees)
        .with_dev_mod(&players)
        .boot()
        .expect("Enki, the brush mod and the packs boot");
    let mut server = booted
        .serve_with(ServeOptions::default().fill_block(format!("{PLAYERS}:floor")))
        .expect("a server");
    let mut client = server.join("builder").expect("a player joins");
    server.step_with(&mut [&mut client], 10).unwrap();
    let mut rig_grant: Vec<String> = BUILD.iter().map(|s| s.to_string()).collect();
    rig_grant.extend(grant.iter().map(|s| s.to_string()));
    set_nodes(&mut server, client.player_id().unwrap(), rig_grant);
    let channel = |server: &mut manifold_mod_test::Server, name: &str| {
        server
            .mod_channel("enki", name)
            .unwrap()
            .unwrap_or_else(|| panic!("Enki declares its `{name}` channel"))
    };
    let edit = channel(&mut server, "edit");
    let brush = channel(&mut server, "brush");
    let reply = channel(&mut server, "script_reply");
    client.send_mod(
        edit,
        postcard::to_allocvec(&EditMsg::Hello { protocol: PROTOCOL }).unwrap(),
    );
    server.step_with(&mut [&mut client], 20).unwrap();
    let floor = format!("{PLAYERS}:floor");
    let top = (-64..64)
        .rev()
        .find(|y| server.block_at([0, *y, 0]).unwrap().as_deref() == Some(floor.as_str()))
        .expect("the world is floor somewhere under x = 0, z = 0");
    Rig {
        server,
        client,
        edit,
        brush,
        reply,
        dirs: vec![enki, brushes, blocks, trees, players],
        top,
        _tmp: tmp,
    }
}

/// Make `player` an ordinary player (not the local host, not an admin, who hold every
/// node and pass every protection) holding the nodes `grant` beyond a player's
/// defaults, `enki.editor` denied; and check it holds `enki.use` exactly when granted.
fn set_nodes(server: &mut manifold_mod_test::Server, player: u64, grant: Vec<String>) {
    let granted = grant.iter().any(|g| g == "enki.use");
    let holds = server
        .with_world(move |w| {
            let cp = w.resource_mut::<manifold_server_state::ConnectionPermission>();
            let mut g = cp
                .grant_of(player)
                .cloned()
                .expect("the player is connected");
            g.level = manifold_engine::PermissionLevel::Player;
            g.local_host = false;
            g.grant = grant;
            g.deny = vec!["enki.editor".to_string()];
            cp.insert_connection(player, g);
            (
                cp.has_node(player, "enki.use"),
                cp.has_node(player, "enki.editor"),
            )
        })
        .unwrap();
    assert_eq!(holds, (granted, false), "the player's nodes are as given");
}

/// Send a stroke of one sphere dab of `brush` at `at` and step `ticks`: Enki's last
/// word on it, if it said one.
fn send(rig: &mut Rig, stroke: u64, brush: &str, at: [i32; 3], ticks: u32) -> Option<ScriptReply> {
    let begin = BrushBegin {
        stroke,
        brush: enki_support::brush_ref(brush),
        space: enki::protocol::DEFAULT_SPACE,
        options: OptionValues(Vec::new()),
        shape: enki_script::stroke::BrushShape::Sphere,
        radius: 2,
        mask: None,
        seed: 1,
        once_at: None,
    };
    for msg in [
        BrushMsg::Begin(begin),
        BrushMsg::Dabs {
            stroke,
            dabs: vec![at],
        },
        BrushMsg::End { stroke },
    ] {
        rig.client
            .send_mod(rig.brush, postcard::to_allocvec(&msg).unwrap());
    }
    for _ in 0..ticks {
        rig.server.step_with(&mut [&mut rig.client], 1).unwrap();
        if let Some(last) = rig.replies().into_iter().find(|r| last_word(r, stroke)) {
            return Some(last);
        }
    }
    None
}

fn last_word(r: &ScriptReply, stroke: u64) -> bool {
    match r {
        ScriptReply::Committed { stroke: s, .. } | ScriptReply::Rejected { stroke: s, .. } => {
            *s == stroke
        }
        _ => false,
    }
}

/// Every reply Enki sent about `stroke`.
fn about(rig: &Rig, stroke: u64) -> Vec<ScriptReply> {
    rig.replies()
        .into_iter()
        .filter(|r| format!("{r:?}").contains(&format!("stroke: {stroke}")))
        .collect()
}

fn around(at: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    (
        [at[0] - 3, at[1] - 3, at[2] - 3],
        [at[0] + 3, at[1] + 3, at[2] + 3],
    )
}

/// [E8; the permission decided by the owner, 2026-11-18] A stroke needs `enki.use`.
#[test]
fn a_stroke_needs_enki_use() {
    let mut rig = rig_holding(&[]);
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    assert_eq!(send(&mut rig, 1, "strata", at, 200), None, "no answer");
    assert!(about(&rig, 1).is_empty(), "{:?}", about(&rig, 1));
    assert_eq!(rig.cells(min, max), before, "nothing written");
    assert_eq!(rig.commits().len(), commits);
    // Granted `enki.use` (and still not `enki.editor`), the same stroke commits.
    let player = rig.client.player_id().unwrap();
    let mut grant: Vec<String> = BUILD.iter().map(|s| s.to_string()).collect();
    grant.push("enki.use".into());
    set_nodes(&mut rig.server, player, grant);
    rig.server.step_with(&mut [&mut rig.client], 5).unwrap();
    let reply = send(&mut rig, 2, "strata", at, 600).expect("an answer");
    assert!(
        matches!(reply, ScriptReply::Committed { .. }),
        "with enki.use it commits: {reply:?}"
    );
    assert_ne!(rig.cells(min, max), before);
    assert_eq!(rig.commits().len(), commits + 1);
}

/// [E7] Editor code runs only for players with the editor permission (`enki.use`):
/// without it the brush's code never runs.
#[test]
fn editor_code_runs_only_for_a_player_with_the_editor_permission() {
    let mut rig = rig_holding(&[]);
    let at = [0, rig.top - 3, 0];
    // `broken` faults at its line at every target: had it run, Enki would say so.
    assert_eq!(send(&mut rig, 1, "broken", at, 200), None, "it never ran");
    assert!(about(&rig, 1).is_empty(), "{:?}", about(&rig, 1));
    let player = rig.client.player_id().unwrap();
    let mut grant: Vec<String> = BUILD.iter().map(|s| s.to_string()).collect();
    grant.push("enki.use".into());
    set_nodes(&mut rig.server, player, grant);
    rig.server.step_with(&mut [&mut rig.client], 5).unwrap();
    let reply = send(&mut rig, 2, "broken", at, 600).expect("an answer");
    let ScriptReply::Rejected {
        reason: ScriptReject::BrushFailed { brush, error },
        ..
    } = reply
    else {
        panic!("with the permission the code runs, and faults: {reply:?}")
    };
    assert_eq!(brush, format!("{MOD}:broken"));
    assert_eq!(error.code, "patina.fault");
    assert!(
        format!("{:?}", error.text).contains("scripts/broken.pta:4: "),
        "{:?}",
        error.text
    );
}

/// [E4] A stroke commits as an edit: a protection refuses it in its words, and a
/// commit is one transaction acting as the player, its cells in the change log.
#[test]
fn a_protection_refuses_a_stroke_and_a_commit_is_in_the_change_log() {
    let mut rig = rig_holding(&["enki.use"]);
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    // A protection over the dab, of a node the player doesn't hold.
    let (lo, hi) = (min, max);
    rig.server
        .with_world(move |w| {
            use manifold_mod_types::contract::{BlockBox, BlockPos, VolumeRef};
            w.resource_mut::<manifold_server_state::protections::Protections>()
                .set(
                    MOD,
                    vec![
                        manifold_wasm_host_core::capability::protections::GuestProtection {
                            volume: VolumeRef::World(
                                *manifold_world::WorldSpaceId::DEFAULT.as_bytes(),
                            ),
                            boxes: vec![BlockBox::new(
                                BlockPos::new(lo[0], lo[1], lo[2]),
                                BlockPos::new(hi[0], hi[1], hi[2]),
                            )],
                            node: "patina-r7-proofs-4-d.claim".into(),
                            reason: manifold_l10n_types::LocalizedText::plain("Kept by the test"),
                            until_restart: false,
                        },
                    ],
                    |_| true,
                )
                .expect("the protection is set")
        })
        .unwrap();
    let reply = send(&mut rig, 1, "strata", at, 600).expect("an answer");
    let ScriptReply::Rejected {
        reason: ScriptReject::Edit(Rejection::Protected(words)),
        ..
    } = reply
    else {
        panic!("the protection refuses the stroke: {reply:?}")
    };
    assert_eq!(words.as_plain(), Some("Kept by the test"), "{words:?}");
    assert_eq!(rig.cells(min, max), before, "nothing written");
    assert_eq!(rig.commits().len(), commits);
    // Lifted, the stroke commits: one transaction, acting as the player, every cell
    // it changed in the space's change log.
    rig.server
        .with_world(|w| {
            w.resource_mut::<manifold_server_state::protections::Protections>()
                .set(MOD, Vec::new(), |_| true)
                .unwrap()
        })
        .unwrap();
    let cursor = rig
        .server
        .read_world(|w| {
            w.resource::<manifold_world::WorldSpaces>()
                .space(manifold_world::WorldSpaceId::DEFAULT)
                .expect("the default space")
                .change_cursor_now()
        })
        .unwrap();
    let reply = send(&mut rig, 2, "strata", at, 600).expect("an answer");
    assert!(matches!(reply, ScriptReply::Committed { .. }), "{reply:?}");
    let after = rig.cells(min, max);
    let painted: Vec<[i32; 3]> = before
        .iter()
        .zip(&after)
        .filter(|(b, a)| b.1 != a.1)
        .map(|(_, a)| a.0)
        .collect();
    assert!(!painted.is_empty());
    let peer = rig.client.player_id().unwrap();
    let (actor, n) = rig
        .server
        .read_world(|w| {
            let log = w.resource::<manifold_server_state::transaction::TxnCommitLog>();
            let all: Vec<_> = log.since(0).collect();
            (all.last().map(|c| c.actor.clone()), all.len())
        })
        .unwrap();
    assert_eq!(n, commits + 1, "one transaction");
    match actor {
        Some(manifold_mod_types::contract::Actor::Player(p)) => {
            assert_eq!(p.peer, peer, "{p:?}");
        }
        other => panic!("the commit acts as the player: {other:?}"),
    }
    let logged = rig
        .server
        .read_world(move |w| {
            use manifold_world::change_log::{ChangeItem, WorldChange};
            let edge = manifold_world::chunk::CHUNK_SIZE as i32;
            let spaces = w.resource::<manifold_world::WorldSpaces>();
            let space = spaces
                .space(manifold_world::WorldSpaceId::DEFAULT)
                .expect("the default space");
            let mut cursor = cursor;
            let mut cells = std::collections::BTreeSet::new();
            let mut chunks = std::collections::BTreeSet::new();
            for item in space.changes_since(&mut cursor) {
                match item {
                    ChangeItem::Change(WorldChange::Cell { pos, .. }) => {
                        cells.insert([pos.x, pos.y, pos.z]);
                    }
                    ChangeItem::Change(WorldChange::Chunk { coord, changed }) => match changed {
                        Some(list) => {
                            for (local, _) in list.iter() {
                                cells.insert([
                                    coord.x * edge + i32::from(local.x),
                                    coord.y * edge + i32::from(local.y),
                                    coord.z * edge + i32::from(local.z),
                                ]);
                            }
                        }
                        None => {
                            chunks.insert([coord.x, coord.y, coord.z]);
                        }
                    },
                    ChangeItem::Overrun => panic!("the change log overran"),
                    _ => {}
                }
            }
            (cells, chunks)
        })
        .unwrap();
    let edge = manifold_world::chunk::CHUNK_SIZE as i32;
    for p in &painted {
        let chunk = [
            p[0].div_euclid(edge),
            p[1].div_euclid(edge),
            p[2].div_euclid(edge),
        ];
        assert!(
            logged.0.contains(p) || logged.1.contains(&chunk),
            "{p:?} is in the change log: {logged:?}"
        );
    }
}

/// [K10] Enki's request carries the values of the blocks a brush names, and a stroke
/// naming a block this server has not registered is refused.
#[test]
fn a_stroke_naming_an_unregistered_block_is_refused() {
    let mut rig = rig_holding(&["enki.use"]);
    let at = [0, rig.top - 3, 0];
    let (min, max) = around(at);
    let before = rig.cells(min, max);
    let commits = rig.commits().len();
    let reply = send(&mut rig, 1, "granite", at, 600).expect("an answer");
    let ScriptReply::Rejected {
        reason: ScriptReject::UnknownNamedBlock { brush, block },
        ..
    } = reply
    else {
        panic!("the stroke is refused: {reply:?}")
    };
    assert_eq!(brush, format!("{MOD}:granite"));
    assert_eq!(block, "base:granite");
    assert_eq!(rig.cells(min, max), before, "nothing written");
    assert_eq!(rig.commits().len(), commits);
    // A brush naming only registered blocks strokes as ever.
    let reply = send(&mut rig, 2, "strata", at, 600).expect("an answer");
    assert!(matches!(reply, ScriptReply::Committed { .. }), "{reply:?}");
}
