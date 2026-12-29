//! Names, types and effects: item trees and signatures per file, then one check per
//! body, giving typed bodies for lowering (docs/compiler-architecture.md,
//! "Resolution and checking").

pub mod access;
pub mod asset_ext;
mod body_ref;
pub mod check;
pub mod data;
mod data_traits;
pub mod defaults;
pub mod diag;
pub mod dialect;
pub mod effects;
pub mod endless;
pub mod grade;
pub mod instances;
pub mod interface;
pub mod interval;
pub mod items;
pub mod kinds;
pub mod limits;
pub mod made;
pub(crate) mod patterns;
pub mod prelude;
pub mod purity;
pub mod remote_starts;
pub mod runs;
pub mod summary;
pub mod surface;
pub mod thir;
pub mod trait_stub;
pub mod ty;
pub mod unique;
pub mod waiting;
pub mod waits;

pub use body_ref::BodyRef;
pub use check::{BodySyntax, CheckCx, Checked, check_body, check_handler};
pub use diag::{Diagnostic, Edit, Fix, Severity};
pub use interface::Interface;
pub use items::{
    Assets, Audience, Const, FileItems, FnSig, Got, HandlerSig, Held, Holder, ItemCx, SOURCE,
    SettingSig, TIMER_VAR, UnitSig, UpgradeSig, VarSig, file_items, host_event_name,
    mod_event_name, raise_name, raise_name_in, timer_body_name, timer_task_var, unit_identity,
};
pub use kinds::{KindId, UnitExt};
pub use patina_host::roles::{AssetRole, GlobalRole, SavedKindRole, TypeRole};
pub use prelude::HostPrelude;
pub use thir::TypedBody;
pub use ty::{HostTy, Names, Repr, Ty};
