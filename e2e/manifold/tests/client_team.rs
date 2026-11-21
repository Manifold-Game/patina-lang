//! client-team in the engine (`specs/client-team-compiler.brief.md`): the compiler
//! halves of items-screens-1's E1 to E4 and reach-1's E1 and E2, on the engine's
//! halves (bulk-12). The test mod `tests/mods/patina-input` is on every player's body:
//! a server `Gauge` and a client `Sight` that needs it.
//!
//! - a HUD layer on a player's machine shows a var client code counts there
//!   (`Bind("me/patina-input:sight.frames")`), read through the engine's own binding
//!   resolver (items-screens-1 E1);
//! - client code's `requests.send` reaches the server's `on request` with its values
//!   (E4: the harness's machines send what client code queues).

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server, Viewer, ViewerOptions};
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
    /// `n` ticks, each with a frame on both machines after it.
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [&mut self.presser], &mut [&mut self.viewer], 1)
                .unwrap();
            self.presser.frame(DT);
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
    if let Some(bytes) = support::part_or_none(&mut r.server, body, "patina-input:sight--client")
    {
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
