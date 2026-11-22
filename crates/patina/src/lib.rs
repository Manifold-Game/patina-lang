//! The `patina` command as a library: building a mod folder ([`driver`]) over a disk
//! the tests can stand in for ([`disk`]), publishing it through the engine's packer
//! ([`publish`]), and formatting scripts ([`fmt`]). `main.rs` is the command line around
//! it.

pub mod archive;
pub mod disk;
pub mod driver;
pub mod fmt;
pub mod install;
pub mod lsp;
pub mod publish;
