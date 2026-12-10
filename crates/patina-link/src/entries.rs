//! Functions the core's link code calls that a backend provides: how a run fails
//! with a reason. A backend that links any of the core's codecs defines them
//! (Manifold's say the reason through its diagnostics import).

/// `patina.host.fail_here(reason, len)`: end the run, failed, with `reason` (text in
/// memory) said where the host shows a script's problems. It does not return.
pub const FAIL_HERE: &str = "patina.host.fail_here";

/// `patina.host.fail_joined(a, a_len, b, b_len, c, c_len)`: [`FAIL_HERE`] with the
/// three texts one after another as the reason. What was refused, how, and the
/// host's own words are each kept once in the module and joined only when a run
/// fails: one sentence for every host function and every way it can refuse was most
/// of a mod's text.
pub const FAIL_JOINED: &str = "patina.host.fail_joined";
