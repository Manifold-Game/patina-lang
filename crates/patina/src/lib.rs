//! The `patina` command as a library: building a mod folder ([`driver`]) over a disk
//! the tests can stand in for ([`disk`]), and publishing it through the engine's packer
//! ([`publish`]). `main.rs` is the command line around it.

pub mod disk;
pub mod driver;
pub mod publish;
