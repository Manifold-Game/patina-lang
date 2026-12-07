//! The `patina` command as a library: building a mod folder ([`driver`]) over a disk
//! the tests can stand in for ([`disk`]), publishing it through the engine's packer
//! ([`publish`]), and Manifold's host of the command line ([`host`]). `main.rs` is
//! `patina_cli::main_with` over it; formatting is the command's for every host
//! ([`fmt`], `patina_cli`'s).

pub mod archive;
pub mod disk;
pub mod driver;
pub mod host;
pub mod install;
pub mod lsp;
pub mod publish;

pub use patina_cli::fmt;
