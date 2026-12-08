//! The site table, as a host reads it: where a fault is, from the number the module
//! says it at.
//!
//! A module built by the generic backend says a fault through the host's
//! `guest.fault` as a site's number and a reason ([`super::faults`]). The sites, with
//! the files they are in and the code offsets each statement starts at, are in the
//! debug section the backend writes beside the code ([`super::DEBUG_SECTION`],
//! `patina_wasm::debug`'s format). A host reads it once, when it loads the module,
//! and turns a site into `scripts/bank.pta:9`:
//!
//! ```ignore
//! let sites = SiteTable::of(&component_bytes);
//! // in the host's `fault(site, why)`:
//! eprintln!("{}", sites.say(site, &why)); // scripts/bank.pta:9: `+` overflowed: …
//! ```
//!
//! A shipped module keeps no debug section (its paths and lines stay home), so its
//! table is empty and a fault says its reason alone.
//!
//! **A trap the module didn't say** (code that ran out of fuel or stack, or a mod of
//! another toolchain that traps) is placed by the code offset a host with backtraces
//! reads from the trap ([`SiteTable::line_at`]): the debug section's line rows map
//! each function's offsets to statements. A Rust mod's toolchain joins in by writing
//! the same section, its rows read from the DWARF line program its compiler emits.

use patina_wasm::debug;

/// The sites, files and line rows of one module's debug section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SiteTable {
    parsed: debug::Parsed,
}

impl SiteTable {
    /// The table of a module, read from its bytes: a component or the core module
    /// itself. Empty when the module keeps no debug section (a shipped build).
    pub fn of(bytes: &[u8]) -> SiteTable {
        patina_wasm::sections::module_custom_section(bytes, super::DEBUG_SECTION)
            .and_then(|s| debug::parse(&s).ok())
            .map(|parsed| SiteTable { parsed })
            .unwrap_or_default()
    }

    /// Where site `site` is, as a fault's line starts: `scripts/bank.pta:9`.
    pub fn place(&self, site: u32) -> Option<String> {
        let (_, file, line, _) = self.parsed.sites.iter().find(|s| s.0 == site)?;
        Some(format!("{}:{line}", self.file(*file)?))
    }

    /// A fault's line as a host shows it: its place, when the module said a site the
    /// table has, then its reason (`scripts/bank.pta:9: `+` overflowed: …`).
    pub fn say(&self, site: Option<u32>, why: &str) -> String {
        match site.and_then(|s| self.place(s)) {
            Some(place) => format!("{place}: {why}"),
            None => why.to_string(),
        }
    }

    /// Where the code at byte `offset` of function `func`'s body (from its locals
    /// declaration, as a backtrace's frame gives it) is: the statement that starts
    /// at or before it, as `scripts/bank.pta:9`.
    pub fn line_at(&self, func: u32, offset: u32) -> Option<String> {
        let (_, rows) = self.parsed.lines.iter().find(|(f, _)| *f == func)?;
        let (_, file, line, _) = rows.iter().take_while(|r| r.0 <= offset).last()?;
        Some(format!("{}:{line}", self.file(*file)?))
    }

    fn file(&self, id: u32) -> Option<&str> {
        self.parsed
            .files
            .iter()
            .find(|f| f.0 == id)
            .map(|f| f.1.as_str())
    }
}
