//! The toy host less some of what its `host.json` declares: a host that doesn't
//! declare it, for the checks that refuse what such a host can't carry.

use std::sync::Arc;

use patina_backend::HostBackend;
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use patina_toy::ToyHost;

/// The toy's `guest.mods` lines that carry events between mods.
pub const EVENT_LINES: &str =
    ",\n      \"raise\": \"toy:host/mods#raise\",\n      \"hear\": \"hear\"";

/// The toy's `guest.tasks` line that carries answers to paused calls between runs.
pub const SIGNAL_LINES: &str = ",\n      \"signals\": { \"send\": \"toy:host/tasks#send\", \"listen\": \"toy:host/tasks#listen\", \"deliver\": \"deliver\" }";

/// The toy's backend, its `host.json` less `lines`, which it must hold.
pub fn toy_without(lines: &str) -> Arc<dyn HostBackend> {
    let json = patina_toy::HOST_JSON.replace(lines, "");
    assert_ne!(json, patina_toy::HOST_JSON, "the toy declares {lines}");
    let wit = WitSources {
        packages: vec![(
            "toy".into(),
            vec![("toy/toy.wit".into(), patina_toy::WIT.into())],
        )],
    };
    let bundle = HostBundle::from_texts(&json, None, None, wit).expect("the bundle");
    let backend = GenericBackend::new("toy", bundle, ToyHost.prelude_source()).expect("it loads");
    Arc::new(backend)
}
