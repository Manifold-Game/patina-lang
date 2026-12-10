//! The front end these tests check scripts with (`patina_interp::front::Front`), over
//! the toy host's prelude and profile (`hosts/toy`): the scripts write its words
//! (`actor`). Lowering a host's own constructs is that host's test.

#![allow(dead_code)]

use patina_interp::front::{Checked, Compiled, Front, Typed};
use patina_sema::{Assets, Diagnostic};

/// The front end over the toy host's prelude. The toy's own build refuses what its
/// data-only link can't carry (`random`, an `upgrade`: [`patina_sema::limits`]); these
/// tests lower the core's constructs, which the interpreter runs, so this front end
/// takes the prelude without those limits.
pub fn front() -> Front {
    patina_toy::ToyHost
        .front()
        .with_limits(patina_sema::limits::Limits::default())
}

/// [`Front::compile`] on [`front`].
pub fn compile(src: &str) -> Compiled {
    front().compile(src)
}

/// [`Front::check`] on [`front`].
pub fn check(src: &str) -> Checked {
    front().check(src)
}

/// [`Front::check_with`] on [`front`].
pub fn check_with(src: &str, assets: &Assets) -> Checked {
    front().check_with(src, assets)
}

/// [`Front::diagnostics`] on [`front`].
pub fn diagnostics(src: &str) -> Vec<Diagnostic> {
    front().diagnostics(src)
}

/// [`Front::typed`] on [`front`].
pub fn typed(src: &str, assets: &Assets) -> Typed {
    front().typed(src, assets)
}
