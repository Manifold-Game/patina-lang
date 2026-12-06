//! The codes Manifold raises: its checker rules' ([`super::ManifoldDialect`]) and its
//! backend's (screens, data files, the package).

use patina_sema::dialect::CodeInfo;

/// Every code the Manifold host owns, with its error-index title. `codes.in` is
/// generated from the sources and the index; `patina-db`'s reference test keeps it
/// exact.
pub static CODES: &[CodeInfo] = &include!("codes.in");

/// The core's codes Manifold's rules raise too: a host's case of a core rule (a brain
/// hook that must compute only is P0491, as a struct's function is), whose code stays
/// the core's. Kept in `borrowed.in`, as `codes.in` is, so the index's scan of the
/// sources finds where each is raised, not this list.
pub static BORROWED: &[&str] = &include!("borrowed.in");
