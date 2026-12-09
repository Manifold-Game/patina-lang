//! `patina interface check <file>`: an interface file checked as a dependent reads it,
//! for any toolchain that writes one [the mod-interfaces proposal, design 1].
//!
//! Another toolchain (a Rust mod's `cargo mod`) writes its mod's interface as Patina
//! declarations (`docs/reference/interfaces.md`), and runs this in its tests: the
//! interface is read as a mod that depends on it would read it, on the host the
//! command carries, and every mistake is told at its place in the file. A host's
//! `patina` command calls [`check_interface`] for the command.

use std::sync::Arc;

use patina_backend::{HostBackend, ShapeLedger};
use patina_sema::{Diagnostic, Interface};
use patina_syntax::{TextRange, parse_file};

use crate::Db;

/// The mod a checked interface is read for: one that depends on it and declares
/// nothing.
const PROBE: &str = "interface-check";

/// What is wrong with the interface file at `path`, whose bytes are `data`, read as
/// mod `module`'s on `backend`'s host: P0239 when its header can't be read, then its
/// text's syntax errors, then what a dependent's check of it says (P0236 and P0239
/// for what its producer may not declare, P0238 for a mark no one declares, a name it
/// gives no type for). Every diagnostic is in `path`, at its place in the file.
pub fn check_interface(
    backend: Arc<dyn HostBackend>,
    path: &str,
    module: &str,
    data: &[u8],
) -> Vec<Diagnostic> {
    let text = String::from_utf8_lossy(data);
    let header_len = text.find('\n').map_or(text.len(), |i| i + 1) as u32;
    let iface = match Interface::read_section(module, data) {
        Ok(i) => i,
        Err(why) => {
            return vec![
                Diagnostic::error(
                    "P0239",
                    TextRange::new(0, header_len.saturating_sub(1)),
                    format!("the interface's header can't be read: {why}"),
                )
                .help("a header is `patina-interface 3 producer=<tool>/<version> edition=<edition> ns=<namespace>`")
                .in_file(path),
            ];
        }
    };
    let shift = |d: Diagnostic| {
        let mut d = d.in_file(path);
        d.range = TextRange::new(d.range.start + header_len, d.range.end + header_len);
        d
    };
    let parse = parse_file(&iface.text);
    if !parse.errors.is_empty() {
        return parse
            .errors
            .iter()
            .map(|e| shift(Diagnostic::error(e.code, e.range, e.message.clone())))
            .collect();
    }
    let surface = iface.path();
    let mut db = Db::new(backend);
    db.set_interfaces(vec![iface]);
    db.check(PROBE, &ShapeLedger::default())
        .diagnostics
        .into_iter()
        .filter(|d| d.file == surface)
        .map(shift)
        .collect()
}
