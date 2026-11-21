//! client-team in the engine (`specs/client-team-compiler.brief.md`): the compiler
//! halves of items-screens-1's E1 to E4 and reach-1's E1 and E2, on the engine's
//! halves (bulk-12). The test mod `tests/mods/patina-input` is on every player's body:
//! a server `Gauge` and a client `Sight` that needs it.
//!
//! - a HUD layer on a player's machine shows a var client code counts there
//!   (`Bind("me/patina-input:sight.frames")`), read through the engine's own binding
//!   resolver (items-screens-1 E1);
//! - client code's `requests.send` reaches the server's `on request` with its values
//!   (E4: the harness's machines send what client code queues);
//! - client code hears a Local key pressed on its machine once, and reads it held each
//!   frame, from the engine's action states: the key injected through the engine's own
//!   input runtime (`/input inject`'s path) on the viewer (E2);
//! - server code reads the key a body's player holds, each tick (E3);
//! - a team kind's code moves its player out of a team and back in, reads each change
//!   back in the same run, is refused a second join, lists the player's teams of
//!   another kind, and disbands the team (reach-1 E1, E2): the mod `patina-e2e-teams`,
//!   written here.

mod support;

use manifold_mod_test::{
    ModTest, Presser, PresserOptions, ServeOptions, Server, Viewer, ViewerOptions,
};
use manifold_ui_protocol::{BindingPath, BindingValue, BindingValueKind};
use manifold_ui_runtime::binding_resolver_ctx::BindingResolverCtx;
use support::{Session, copy_sources, player_pack, repo};

const MOD: &str = "patina-input";
const DT: f32 = 1.0 / 60.0;

/// The gauge's parts and the client component's on every player's body.
const PARTS: &[&str] = &[
    "patina-input:gauge",
    "patina-input:gauge--public",
    "patina-input:sight",
];

struct Rig {
    _session: Session,
    server: Server,
    presser: Presser,
    viewer: Viewer,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let standins = repo().join("tests/mods/base-standins");
    let mut session = Session::open(&dir, std::slice::from_ref(&standins));
    session.build().expect("the mod compiles");
    let players = tmp.path().join("patina-e2e-input");
    player_pack(&players, "patina-e2e-input", PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&standins)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-input:floor"),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Ada",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    let mut viewer = server
        .join_viewer("Bo", ViewerOptions { player_model: None })
        .expect("another player joins");
    server
        .step_with_viewers(&mut [&mut presser], &mut [&mut viewer], 60)
        .unwrap();
    Rig {
        _session: session,
        server,
        presser,
        viewer,
        _tmp: tmp,
    }
}

impl Rig {
    /// `n` ticks, each with a frame on both machines after it. Before the viewer's
    /// frame its input is evaluated, as a host does each frame (`RawInputThisFrame`,
    /// left empty: nobody is at the keys, and an injected press is the runtime's own),
    /// which the harness's viewer leaves to its host.
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [&mut self.presser], &mut [&mut self.viewer], 1)
                .unwrap();
            self.presser.frame(DT);
            manifold_client_state::evaluate_input_frame(self.viewer.world_mut());
            self.viewer.frame(DT);
        }
    }

    /// The viewer's own body on the server.
    fn viewer_body(&mut self) -> u64 {
        let player = self.viewer.player_id().expect("joined");
        support::body_of(&mut self.server, player).expect("its body")
    }

    /// What a HUD binding of the viewer's machine reads, through the engine's
    /// resolver and the readers the client installs.
    fn hud(&self, path: &str) -> Option<BindingValue> {
        manifold_client_state::install_hud_readers();
        let parsed = BindingPath::parse(path).expect("parses");
        let binding =
            manifold_ui_runtime::resolver::resolve_with_kind(&parsed, BindingValueKind::F32)
                .unwrap_or_else(|e| panic!("{path}: {e}"));
        BindingResolverCtx::new(self.viewer.world()).read(&binding)
    }
}

/// A number a binding reads, whatever kind the engine gives it as.
fn number(v: Option<BindingValue>) -> Option<f64> {
    match v? {
        BindingValue::F32(x) => Some(f64::from(x)),
        BindingValue::U16(x) => Some(f64::from(x)),
        BindingValue::U32(x) => Some(f64::from(x)),
        BindingValue::Str(s) => s.parse().ok(),
        other => panic!("not a number: {other:?}"),
    }
}

/// items-screens-1 E1: client code's var, kept on this machine's body, is what its
/// HUD shows; it grows a frame at a time, and the server never has it.
#[test]
fn a_hud_shows_a_var_client_code_keeps_on_this_machine() {
    let mut r = rig();
    r.run(5);
    let first = number(r.hud("me/patina-input:sight.frames")).expect("the HUD reads the var");
    assert!(first >= 5.0, "a frame at a time: {first}");
    r.run(3);
    let later = number(r.hud("me/patina-input:sight.frames")).unwrap();
    assert_eq!(later, first + 3.0, "three frames more");
    // What client code counts stays on its machine: the server's copy of the part,
    // if it keeps one, is never written.
    let body = r.viewer_body();
    if let Some(bytes) = support::part_or_none(&mut r.server, body, "patina-input:sight--client") {
        assert_eq!(
            support::int_at(&bytes, &mut 0),
            0,
            "client code's vars never reach the server"
        );
    }
}

/// items-screens-1 E4 (and I2 end to end): each beat the server counts, the player's
/// own machine says back with `requests.send`, and the server's `on request` sets
/// it; the HUD binds the synced answer too.
#[test]
fn client_code_s_request_reaches_the_server_s_handler() {
    let mut r = rig();
    r.run(40);
    let body = r.viewer_body();
    let gauge = support::part(&mut r.server, body, "patina-input:gauge--public");
    let ints = support::ints(&gauge);
    let (beats, echoed) = (ints[0], ints[1]);
    assert!(beats >= 2, "the server beat: {ints:?}");
    assert!(
        echoed >= 1 && echoed <= beats,
        "the player's machine said a beat back: {ints:?}; {:?}",
        support::problems(&mut r.server)
    );
    let shown = number(r.hud("me/patina-input:gauge.echoed")).expect("the answer is shown");
    assert!(shown >= 1.0, "{shown}");
}

/// The viewer's own body's client-only `Sight` vars on its machine: frames, told,
/// zooms, zoom frames.
fn sight(viewer: &Viewer) -> Vec<i64> {
    let me = viewer.local_player().expect("the viewer's body");
    let bytes = viewer
        .component(me.entity, "patina-input:sight--client")
        .expect("the client part on this machine");
    support::ints(&bytes)
}

/// items-screens-1 E2: a Local key pressed on the viewer's machine for six ticks,
/// through the engine's own input runtime and tick builder, is heard by client code's
/// `on press` once and read held by `on frame`; the HUD shows the count, and the
/// count client code sends reaches the server.
#[test]
fn client_code_hears_a_local_key_pressed_and_held_on_its_machine() {
    let mut r = rig();
    r.run(5);
    assert_eq!(sight(&r.viewer)[2..], [0, 0], "nothing pressed yet");
    r.viewer
        .world_mut()
        .resource_mut::<manifold_client_state::input::InputRuntime>()
        .sys
        .inject(
            "patina-input:zoom",
            manifold_input::Injection::Press { ticks: 6 },
        )
        .expect("the session declares the zoom");
    r.run(16);
    let v = sight(&r.viewer);
    assert_eq!(v[2], 1, "one press, heard once: {v:?}");
    assert!(
        v[3] >= 4 && v[3] <= 10,
        "held for about six ticks of frames: {v:?}"
    );
    let shown = number(r.hud("me/patina-input:sight.zooms")).expect("the HUD shows it");
    assert_eq!(shown, 1.0);
    let body = r.viewer_body();
    let gauge = support::ints(&support::part(
        &mut r.server,
        body,
        "patina-input:gauge--public",
    ));
    assert_eq!(gauge[3], 1, "the count client code sent: {gauge:?}");
}

/// items-screens-1 E3: server code reads, each tick, the key the body's player holds,
/// as the server played their input; nothing once they let go.
#[test]
fn server_code_reads_the_key_a_body_s_player_holds() {
    let mut r = rig();
    r.run(5);
    let player = r.presser.player_id().expect("joined");
    let body = support::body_of(&mut r.server, player).expect("ada's body");
    let charged = |r: &mut Rig| {
        support::ints(&support::part(
            &mut r.server,
            body,
            "patina-input:gauge--public",
        ))[2]
    };
    assert_eq!(charged(&mut r), 0, "nothing held yet");
    for _ in 0..12 {
        r.presser.hold(&["patina-input:charge"]).unwrap();
        r.run(1);
    }
    r.presser.idle();
    r.run(6);
    let held = charged(&mut r);
    assert!(
        held >= 4,
        "counted while held: {held}; {:?}",
        support::problems(&mut r.server)
    );
    r.run(10);
    assert_eq!(charged(&mut r), held, "nothing counted after it was let go");
}

// ---- reach-1 E1, E2: teams changed from a team kind's code ----------------------------

const TEAMS: &str = "patina-e2e-teams";

const PARTY: &str = "// A party's own code on its member's body: it moves its player out of the
// party and back in, reading each change back in the same run, is refused a second
// join, lists their guilds, and disbands the party.
component Party {
    sync var guilds = 0
    sync var left = 0
    sync var rejoined = 0
    sync var refused = 0
    sync var ended = 0

    on press(@patina-e2e-teams:shuffle) {
        for p in entity.players {
            guilds = p.teams(@patina-e2e-teams:guild).count
            if let t = p.team(Party) {
                t.leave(p)
                left = p.teams(Party).count
                t.join(p) ?? return
                rejoined = p.teams(Party).count
                match t.join(p) {
                    .already_member => { refused += 1 }
                    else => {}
                }
            }
        }
    }

    on press(@patina-e2e-teams:part) {
        for p in entity.players {
            if let t = p.team(Party) {
                t.disband()
                ended = 10 + p.teams(Party).count
            }
        }
    }
}
";

/// A button of the teams mod, as the test mods declare one.
fn button(key: &str, order: u32) -> String {
    format!(
        "    (
        key: \"{key}\",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [],
        category: Some(\"interaction\"),
        order: {order},
        sampling: State,
        accumulation: None,
        consume: true,
        a11y: (toggle: false, repeat_to_hold: None),
        remappable: true,
        shares_with: [],
        command: None,
        processors_ron: [],
    ),
"
    )
}

/// The members of team `id` (a durable id) on the server, or none once it is gone.
fn members(server: &mut Server, id: u64) -> Option<usize> {
    server
        .with_world(move |world| {
            let e = manifold_engine::entity_identity::resolve(world, id)?;
            Some(manifold_engine::teams::members(world, e).len())
        })
        .unwrap()
}

#[test]
fn a_team_kind_s_code_changes_its_team_and_reads_the_changes_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(TEAMS);
    let toml = format!(
        "[package]\nid = \"{TEAMS}\"\nname = \"{TEAMS}\"\ndisplay_name = \"{TEAMS}\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"teams.component.wasm\"\ndata_format = 1\n\n[runtime]\nmemory = \"scratch\"\n"
    );
    support::write(&dir, "mod.toml", &toml);
    support::write(
        &dir,
        "data/team_kinds/party.ron",
        &format!("(id: \"{TEAMS}:party\", allied: true, per_player: One)\n"),
    );
    support::write(
        &dir,
        "data/team_kinds/guild.ron",
        &format!("(id: \"{TEAMS}:guild\", per_player: Many)\n"),
    );
    support::write(
        &dir,
        "data/declarations/actions.ron",
        &format!(
            "[\n{}{}]\n",
            button(&format!("{TEAMS}:shuffle"), 10),
            button(&format!("{TEAMS}:part"), 11)
        ),
    );
    support::write(&dir, "scripts/party.pta", PARTY);
    let mut session = Session::open(&dir, &[]);
    session.build().expect("the party compiles");
    let players = tmp.path().join("patina-e2e-teams-pack");
    player_pack(
        &players,
        "patina-e2e-teams-pack",
        &[&format!("{TEAMS}:party"), &format!("{TEAMS}:party--public")],
        true,
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block("patina-e2e-teams-pack:floor"),
        )
        .expect("a development session");
    let mut ada = server
        .join_presser(
            "Ada",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("a player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 40)
        .unwrap();
    let party = server
        .make_team(&format!("{TEAMS}:party"), &[ada.client()])
        .expect("a party with ada");
    for _ in 0..2 {
        server
            .make_team(&format!("{TEAMS}:guild"), &[ada.client()])
            .expect("a guild with ada");
    }
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 4)
        .unwrap();
    let player = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("ada's body");
    let party_vars = |server: &mut Server| {
        support::ints(&support::part(
            server,
            body,
            &format!("{TEAMS}:party--public"),
        ))
    };

    ada.press(&format!("{TEAMS}:shuffle")).unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 10)
        .unwrap();
    // guilds, left, rejoined, refused, ended.
    assert_eq!(
        party_vars(&mut server),
        [2, 0, 1, 1, 0],
        "{:?}",
        support::problems(&mut server)
    );
    assert_eq!(
        members(&mut server, party),
        Some(1),
        "ada is in the party still"
    );

    ada.press(&format!("{TEAMS}:part")).unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut ada], 10)
        .unwrap();
    assert_eq!(
        party_vars(&mut server)[4],
        10,
        "the disband read back: no party"
    );
    assert_eq!(members(&mut server, party), None, "the party is gone");
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:?}");
}
