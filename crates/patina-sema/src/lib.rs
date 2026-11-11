//! Names, types and effects: item trees and signatures per file, then one check per
//! body, giving typed bodies for lowering (docs/compiler-architecture.md,
//! "Resolution and checking").

pub mod check;
pub mod diag;
pub mod items;
pub mod thir;
pub mod ty;

pub use check::{Checked, check_handler};
pub use diag::{Diagnostic, Edit, Fix, Severity};
pub use items::{Audience, ComponentSig, Const, FileItems, HandlerSig, VarSig, file_items};
pub use thir::TypedBody;
pub use ty::Ty;
