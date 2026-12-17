//! The toy host: a small headless host that Patina knows only from data, and the
//! acceptance test that the core is host-neutral.
//!
//! The host is described in `hosts/toy/` (its README says how): a WIT package
//! (`toy:host@0.1.0`: `console.print`, `store.get`/`set`, `clock.now`, and a world
//! that exports `run`), a `host.json` whose `surface` declares the words a toy
//! script writes (`actor`, `saved`, `sole`, `on tick`), and a prelude, `toy.pta`.
//! Nothing in the core names those words: the checker reads them from the profile,
//! and [`patina_link::generic::GenericBackend`] builds a component from the bundle
//! alone. This crate is what is left for a host to write, and the template another
//! host copies:
//!
//! - [`ToyHost`]: the bundle, the prelude, the backend and the front end;
//! - [`build`]: a project's scripts to a checked, linked mod;
//! - [`run`]: the runner, which drives a mod the toy's way ([`run::Plan`]: every
//!   actor's `on start`, then ticks) on one of two tiers, the interpreter
//!   ([`run::interp`]) or the built component's core module on wasmi
//!   ([`run::wasm`]), which must agree;
//! - [`mods`]: several mods in one run, each built against the ones it uses;
//! - [`factory`]: the host on the command line, `patina new|check|build|run|lsp`
//!   (`patina_cli::main_with(&[&ToyHost])`);
//! - [`new`]: `patina new`, a project made from the toy's template
//!   (`hosts/toy/template/`);
//! - [`lsp`]: `patina lsp`, the language server over toy projects.

pub mod build;
pub mod factory;
pub mod lsp;
pub mod mods;
pub mod new;
pub mod run;

use std::sync::Arc;

use patina_backend::{HostBackend, PreludeSource};
use patina_host::{HostBundle, WitSources};
use patina_interp::front::Front;
use patina_link::generic::GenericBackend;
use patina_sema::dialect::DataOnlyDialect;

/// The toy host's `host.json`.
pub const HOST_JSON: &str = include_str!("../../../hosts/toy/host.json");
/// The toy host's WIT package, `toy:host@0.1.0`.
pub const WIT: &str = include_str!("../../../hosts/toy/wit/toy.wit");
/// The toy host's prelude: the signatures of what a toy script calls.
pub const PRELUDE: &str = include_str!("../../../hosts/toy/toy.pta");

/// The toy host's id: what a project's `patina.toml` names (`host = "toy"`).
pub const ID: &str = "toy";

/// The toy host. It has no state: each method reads the bundle compiled into this
/// crate.
#[derive(Clone, Copy, Debug, Default)]
pub struct ToyHost;

impl ToyHost {
    /// The host's bundle: `host.json` and the WIT package. The toy publishes no
    /// payload schemas and no signature list.
    pub fn bundle(self) -> HostBundle {
        let wit = WitSources {
            packages: vec![("toy".into(), vec![("toy/toy.wit".into(), WIT.into())])],
        };
        HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the toy host's bundle")
    }

    /// How many of the toy's ticks make a second (`guest.tasks.rate`): what a
    /// `wait 1s` waits, in ticks.
    pub fn rate(self) -> u32 {
        self.bundle()
            .description
            .guest
            .and_then(|g| g.tasks)
            .expect("the toy host resumes paused calls")
            .rate
    }

    /// The prelude, as the compiler and the language server name it.
    pub fn prelude_source(self) -> PreludeSource {
        PreludeSource {
            name: "toy.pta".into(),
            text: PRELUDE.into(),
        }
    }

    /// The host's backend: the generic one, over the bundle and the prelude.
    pub fn backend(self) -> Arc<GenericBackend> {
        let backend = GenericBackend::new(ID, self.bundle(), self.prelude_source())
            .expect("the toy host loads");
        Arc::new(backend)
    }

    /// The front end over the toy prelude, with no rules of the host's own and the
    /// generic backend's limits and the members it says read: what the interpreter tier compiles a script with,
    /// refusing what the build refuses.
    pub fn front(self) -> Front {
        let backend = self.backend();
        Front::new(
            PRELUDE,
            self.bundle().description.surface,
            Arc::new(DataOnlyDialect),
        )
        .with_limits(backend.limits().clone())
        .with_reads(&backend.prelude())
    }
}
