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

/// The toy's backend, saying it builds no wait for another mod's event
/// ([`patina_sema::limits::Limits::mod_event_waits`] false): what a backend that
/// doesn't, Manifold's, gives the checker.
pub fn toy_without_mod_event_waits() -> Arc<dyn HostBackend> {
    Arc::new(NoModEventWaits(ToyHost.backend()))
}

/// [`toy_without_mod_event_waits`]: the toy's backend, its prelude's limits less
/// waits for another mod's event.
struct NoModEventWaits(Arc<GenericBackend>);

impl HostBackend for NoModEventWaits {
    fn id(&self) -> &str {
        self.0.id()
    }

    fn bundle(&self) -> &HostBundle {
        self.0.bundle()
    }

    fn prelude(&self) -> patina_sema::HostPrelude {
        let mut p = self.0.prelude();
        p.limits.mod_event_waits = false;
        p
    }

    fn prelude_source(&self) -> patina_backend::PreludeSource {
        self.0.prelude_source()
    }

    fn debug_section(&self) -> &str {
        self.0.debug_section()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn dialect(&self) -> &dyn patina_sema::dialect::Dialect {
        self.0.dialect()
    }

    fn link(
        &self,
        input: &patina_backend::LinkInput<'_>,
    ) -> Result<patina_backend::Linked, String> {
        self.0.link(input)
    }
}
