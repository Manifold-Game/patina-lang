//! The generic half of a host backend: what any backend links a mod with, whatever
//! its host (docs/compiler-architecture.md, "The backend").
//!
//! The core lowers a mod's bodies to PIR ([`patina_ir`]) and encodes PIR as wasm
//! ([`patina_wasm`]). Between the two a backend binds the host: it rewrites host
//! instructions into calls, makes the glue its runtime calls, and links the module.
//! Most of that is the host's, but some is the same for every host, and lives here:
//!
//! - [`codec`]: postcard codecs as PIR, from a host's payload schemas and the
//!   language's types;
//! - [`wire`]: language values across a call between mods, as postcard;
//! - [`start`]: a member's starting value, as cells and as bytes;
//! - [`state`]: a unit's vars as bytes, kept between calls while the heap resets;
//! - [`carry`]: what saved vars become in another build of their unit;
//! - [`finish`]: the end of a link, before the module is encoded;
//! - [`rewrite`]: a walk that rewrites a body's host instructions, at any depth;
//! - [`scan`]: what a body or a module calls, read at any depth;
//! - [`guards`] and [`frames`]: the guards of calls onto another entity, and a
//!   frame's fresh memory;
//! - [`tasks`]: the task runtime a resumable function calls, over a state block;
//! - [`entries`]: the functions this crate's code calls that a backend provides;
//! - [`abi`]: a host function called the way its WIT says, from the prelude's
//!   declaration, with no lowering written for it by hand;
//! - [`generic`]: a whole backend for a host described in data alone.
//!
//! This crate sits above `patina-wasm` and `patina-backend` and below every backend,
//! so that the database and the language server, which only check, need none of it.

pub mod abi;
pub mod carry;
pub mod codec;
pub mod entries;
pub mod finish;
pub mod frames;
pub mod generic;
pub mod guards;
pub mod rewrite;
pub mod scan;
pub mod start;
pub mod state;
pub mod tasks;
pub mod wire;
