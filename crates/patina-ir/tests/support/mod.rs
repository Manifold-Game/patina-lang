//! The front end these tests check scripts with (`patina_interp::front::Front`), over
//! the toy host's prelude and profile (`hosts/toy`): the scripts write its words
//! (`actor`). Lowering a host's own constructs is that host's test.

#![allow(dead_code)]

use patina_interp::front::{Checked, Compiled, Front, Typed};
use patina_sema::{Assets, Diagnostic};

/// The front end over the toy host's prelude.
pub fn front() -> Front {
    patina_toy::ToyHost.front()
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
