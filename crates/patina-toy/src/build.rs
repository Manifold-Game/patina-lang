//! A toy project's scripts to a checked, linked mod: the compiler's database over
//! the toy host's backend.

use std::sync::Arc;

use patina_backend::{Linked, ShapeLedger};
use patina_db::Db;
use patina_link::generic::GenericLinked;
use patina_sema::{Diagnostic, UnitSig};

use crate::ToyHost;

/// A toy mod, built: its component, and its units for the runner.
pub struct Built {
    pub linked: Linked,
    /// The mod's actors, whose handlers say what the runner runs and when.
    pub units: Vec<UnitSig>,
    /// What each unit's `upgrade(old)` reads, as the build found it in the ledger.
    pub upgrade_reads: patina_interp::front::UpgradeReads,
    /// What the build said that is no error (its warnings).
    pub warnings: Vec<Diagnostic>,
    /// The shape ledger a publish of this build records: the ledger it was built
    /// against, with its saved parts' shapes ([`patina_backend::ShapeLedger`]).
    pub ledger: ShapeLedger,
}

/// Build mod `mod_id` from its scripts, each by its path in the mod
/// (`scripts/main.pta`) and its text. Fails with every diagnostic when one is an
/// error.
pub fn build(mod_id: &str, scripts: &[(String, String)]) -> Result<Built, Vec<Diagnostic>> {
    build_against(mod_id, scripts, &ShapeLedger::default())
}

/// [`build`], against the shape ledger of the mod's earlier releases: its saved
/// parts take their versions there, and an `upgrade(old)` reads what they saved.
pub fn build_against(
    mod_id: &str,
    scripts: &[(String, String)],
    ledger: &ShapeLedger,
) -> Result<Built, Vec<Diagnostic>> {
    let mut db = Db::new(ToyHost.backend() as Arc<dyn patina_backend::HostBackend>);
    for (path, text) in scripts {
        db.set_file(path, text.clone());
    }
    built(db.build(mod_id, ledger))
}

/// A database's build of a toy mod, as a [`Built`]: every diagnostic when one is an
/// error.
pub fn built(build: patina_db::Build) -> Result<Built, Vec<Diagnostic>> {
    match build.linked {
        Some(linked) if !build.diagnostics.iter().any(Diagnostic::is_error) => {
            let (units, saved_enums) = GenericLinked::of(&linked)
                .map(|g| (g.units.clone(), g.saved_enums.clone()))
                .unwrap_or_default();
            let upgrade_reads = patina_interp::front::UpgradeReads::of(saved_enums, &units);
            Ok(Built {
                upgrade_reads,
                linked,
                units,
                warnings: build.diagnostics,
                ledger: build.ledger,
            })
        }
        _ => Err(build.diagnostics),
    }
}

/// A diagnostic as an editor shows it: `file:line:col CODE message`, with the place
/// counted from one, then a line for each place it points at (`  file:line:col: what is
/// there`), its help (`  help: …`) and each fix it offers (`  fix: …`). `text` gives a
/// file's text by its path.
pub fn render<'t>(d: &Diagnostic, text: impl Fn(&str) -> Option<&'t str>) -> String {
    let place = |file: &str, at: patina_syntax::TextRange| {
        let lc = text(file).map(|t| {
            let lc = patina_syntax::LineIndex::new(t).line_col(at.start);
            format!(":{}:{}", lc.line, lc.col)
        });
        format!("{file}{}", lc.unwrap_or_default())
    };
    let mut out = format!("{} {} {}", place(&d.file, d.range), d.code, d.message);
    for (at, what) in &d.labels {
        out.push_str(&format!("\n  {}: {what}", place(&d.file, *at)));
    }
    for (file, at, what) in &d.elsewhere {
        out.push_str(&format!("\n  {}: {what}", place(file, *at)));
    }
    if let Some(help) = &d.help {
        out.push_str(&format!("\n  help: {help}"));
    }
    for f in &d.fixes {
        out.push_str(&format!("\n  fix: {}", f.title));
    }
    out
}
