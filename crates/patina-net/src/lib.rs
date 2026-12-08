//! The net host: the core's second test host, described in data alone
//! (`hosts/net`), as the toy is.
//!
//! The toy shows a host of singletons on one machine. The net host shows what the
//! toy doesn't declare, and lacks what the toy has, so that between them the error
//! catalogue's examples build on a real host:
//!
//! - **many nodes:** a copy of each part on each node that carries it
//!   (`guest.instances`), so code reaches another node's parts;
//! - **a local side** beside the authority (`local part`), a replicating modifier
//!   (`shared var`), a rollback modifier (`ahead on press`), records (`table Step in
//!   "steps/"`), input (`on press(@game:jump)`), a per-handle kind (`slot`), a call
//!   another side makes (`on ask buy(…)`), summing cases (`adds n: int`), a way out
//!   of a circle of records (`either`), crews, placed anchors, a prelude trait with a
//!   byte limit and a member the host only sets;
//! - **what it lacks:** no core `print` (its scripts write with `log.line`), no
//!   random numbers, and no ledger, so its conserved kind (`credit`) and the unique
//!   values a var would keep are refused where they are written.
//!
//! [`NetHost`] gives the bundle, the prelude, the generic backend and the front end,
//! as [`patina_toy`'s `ToyHost`] does; nothing in the core names a word of it.
//!
//! [`patina_toy`'s `ToyHost`]: https://github.com/Manifold-Game/patina-lang/tree/HEAD/crates/patina-toy

pub mod run;

use std::sync::Arc;

use patina_backend::PreludeSource;
use patina_host::{HostBundle, WitSources};
use patina_interp::front::Front;
use patina_link::generic::GenericBackend;
use patina_sema::dialect::DataOnlyDialect;

/// The net host's `host.json`.
pub const HOST_JSON: &str = include_str!("../../../hosts/net/host.json");
/// The net host's WIT package, `net:host@0.1.0`.
pub const WIT: &str = include_str!("../../../hosts/net/wit/net.wit");
/// The net host's prelude.
pub const PRELUDE: &str = include_str!("../../../hosts/net/net.pta");

/// The net host's id: what a reference example's fence names (`host=net`).
pub const ID: &str = "net";

/// The net host. It has no state: each method reads the bundle compiled into this
/// crate.
#[derive(Clone, Copy, Debug, Default)]
pub struct NetHost;

impl NetHost {
    /// The host's bundle: `host.json` and the WIT package.
    pub fn bundle(self) -> HostBundle {
        let wit = WitSources {
            packages: vec![("net".into(), vec![("net/net.wit".into(), WIT.into())])],
        };
        HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the net host's bundle")
    }

    /// How many beats make a second (`guest.tasks.rate`): what a `wait 1s` waits,
    /// in beats.
    pub fn rate(self) -> i64 {
        let tasks = self.bundle().description.guest.and_then(|g| g.tasks);
        i64::from(tasks.expect("the net host resumes paused calls").rate)
    }

    /// The prelude, as the compiler and the language server name it.
    pub fn prelude_source(self) -> PreludeSource {
        PreludeSource {
            name: "net.pta".into(),
            text: PRELUDE.into(),
        }
    }

    /// The host's backend: the generic one, over the bundle and the prelude.
    pub fn backend(self) -> Arc<GenericBackend> {
        let backend = GenericBackend::new(ID, self.bundle(), self.prelude_source())
            .expect("the net host loads");
        Arc::new(backend)
    }

    /// The front end over the net prelude, with the generic backend's limits: what
    /// the interpreter tier compiles a script with.
    pub fn front(self) -> Front {
        Front::new(
            PRELUDE,
            self.bundle().description.surface,
            Arc::new(DataOnlyDialect),
        )
        .with_limits(self.backend().limits().clone())
    }
}
