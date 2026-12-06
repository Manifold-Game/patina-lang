//! Names, types and effects: item trees and signatures per file, then one check per
//! body, giving typed bodies for lowering (docs/compiler-architecture.md,
//! "Resolution and checking").

pub mod access;
pub mod blocks;
pub mod brains;
pub mod check;
pub mod client;
pub mod data;
mod data_traits;
pub mod diag;
pub mod editor;
pub mod effects;
pub mod grade;
pub mod hooks;
pub mod instances;
pub mod interface;
pub mod items;
pub mod permissions;
pub mod predict;
pub mod prelude;
pub mod ranges;
pub mod remote_starts;
pub mod runs;
pub mod screen_values;
pub mod surface;
pub mod thir;
pub mod ty;
pub mod unique;
pub mod waiting;

pub use check::{BodySyntax, CheckCx, Checked, check_body, check_handler};
pub use diag::{Diagnostic, Edit, Fix, Severity};
pub use interface::Interface;
pub use items::{
    Assets, Audience, ComponentSig, Const, FileItems, FnSig, Got, HandlerSig, Held, Holder, ItemCx,
    SOURCE, SettingSig, TIMER_VAR, UpgradeSig, VarSig, file_items,
};
pub use prelude::HostPrelude;
pub use thir::TypedBody;
pub use ty::{HostTy, Names, Repr, Ty};
