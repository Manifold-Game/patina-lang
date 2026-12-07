//! The front end these tests check scripts with (`patina_interp::front::Front`), over
//! Manifold's prelude with `Fail`'s one case `other`: no host's fail codes.
//!
//! bridge(stage 8): the toy host's prelude replaces Manifold's here, and the
//! dev-dependency on `patina-manifold` goes. These tests' scripts write Manifold's
//! words (`component`, `entity`, its members), so they are rewritten at the cut, or
//! move with Manifold where they test its lowering.

#![allow(dead_code)]

use patina_interp::front::{Checked, Compiled, Front, Typed};
use patina_sema::{Assets, Diagnostic};

/// The front end over Manifold's prelude.
pub fn front() -> Front {
    Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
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
