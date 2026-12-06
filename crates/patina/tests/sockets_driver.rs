//! A build learns sockets from a dependency's models (`assets/<ns>/models/…/*.model.ron`):
//! `@base:hand_r` names the `hand_r` socket of a dependency's `assets/base/…` model, and
//! without that model it names nothing. No catalog lists a socket by hand [K6;
//! base-lib-3; decisions, "A build learns sockets from a dependency's models"].

mod review_driver_support;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
use review_driver_support::backend;

const GAME: &str = "[package]\nid = \"game\"\nname = \"game\"\ndisplay_name = \"game\"\nversion = \"0.1.0\"\n\
sdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"game.component.wasm\"\n\
data_format = 1\n\n[deps]\nlooks = \"^0.1\"\n\n[runtime]\nmemory = \"scratch\"\n";

const LOOKS: &str = "[package]\nid = \"looks\"\nname = \"looks\"\ndisplay_name = \"looks\"\n\
version = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"data-pack\"\ndata_format = 1\n\n\
[assets]\ndir = \"assets\"\n";

const MODEL: &str = "(\n    profile_version: 2,\n    scale: 1.0,\n    sockets: {\n        \"hand_r\": (node: \"rightItem\"),\n    },\n)\n";

const HUD: &str = "client component Hud {
    on frame {
        draw.ring(at: entity.socket(@base:hand_r), normal: .up, radius: 1m)
    }
}
";

fn build(model: bool) -> Option<patina::driver::Outcome> {
    let backend = backend()?;
    let disk = Rc::new(MemDisk::new());
    let shared: Rc<dyn Disk> = Rc::clone(&disk) as Rc<dyn Disk>;
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(&backend)));
    disk.put("looks/mod.toml", LOOKS);
    if model {
        disk.put("looks/assets/base/models/player/default.model.ron", MODEL);
    } else {
        disk.put("looks/assets/base/models/player/.keep", "");
    }
    disk.put("game/mod.toml", GAME);
    disk.put("game/scripts/hud.pta", HUD);
    let mut game = Session::open(
        shared,
        host as _,
        Path::new("game"),
        &[PathBuf::from("looks")],
    )
    .expect("the mod opens");
    Some(game.build(false, false).expect("it builds"))
}

#[test]
fn a_socket_is_a_dependencys_models() {
    let Some(out) = build(true) else { return };
    assert!(out.built, "{:#?}", out.diagnostics);
    let Some(out) = build(false) else { return };
    assert!(!out.built, "no model, no socket");
    assert!(
        out.diagnostics.iter().any(|d| d.contains("hand_r")),
        "{:#?}",
        out.diagnostics
    );
}
