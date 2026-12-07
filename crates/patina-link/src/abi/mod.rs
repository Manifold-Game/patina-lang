//! Generic canonical-ABI lowering: a host function called the way its WIT says,
//! from the Patina declaration the prelude gives it, with no lowering written for
//! it by hand.
//!
//! When a host is loaded, each member its prelude declares is matched with its WIT
//! function ([`call::plan`]): every parameter and the result get a [`Shape`], which
//! says how the Patina value and the WIT value correspond, or the host is refused
//! with the reason. A link then makes one glue function per member a mod calls
//! ([`call::glue`]) and rewrites the calls into calls of it.
//!
//! What crosses: `int` as any WIT integer but `s16`, `u16` (narrower ones trap on a
//! value that doesn't fit), a host handle as `u64` or `s64`, the carrier (the
//! handle a unit runs for) as `u64` or `s64`, `float` and a quantity in its unit
//! (metres, radians, seconds) as `f64` or `f32`, `bool`, `string`, a plain enum as a
//! WIT `enum` and a struct as a `record` (both matched by name), a host type of a
//! flat layout (a vector) as a `record` of as many fields, slot by slot, `T?` as
//! `option<T>`, a list of any of these
//! but lists and options as `list<T>`, and a member that `fails` with a plain enum
//! as a `result<T, E>`. Resources, variants, tuples, flags, `char` and 16-bit
//! integers are not lowered yet: a host that uses them is refused when it loads.

pub mod call;
pub mod shape;
mod values;

pub use call::{CallPlan, Fails, glue, glue_name, plan};
pub use shape::{Field, IntWidth, Matcher, Shape};
