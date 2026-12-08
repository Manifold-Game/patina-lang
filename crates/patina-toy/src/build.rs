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
            let units = GenericLinked::of(&linked)
                .map(|g| g.units.clone())
                .unwrap_or_default();
            Ok(Built {
                linked,
                units,
                warnings: build.diagnostics,
                ledger: build.ledger,
            })
        }
        _ => Err(build.diagnostics),
    }
}

/// A diagnostic as a line: `file:line:col CODE message`, with the place counted
/// from one, as an editor shows it. `text` gives a file's text by its path.
pub fn render<'t>(d: &Diagnostic, text: impl Fn(&str) -> Option<&'t str>) -> String {
    let at = text(&d.file).map(|t| {
        let at = patina_syntax::LineIndex::new(t).line_col(d.range.start);
        format!(":{}:{}", at.line, at.col)
    });
    format!(
        "{}{} {} {}",
        d.file,
        at.unwrap_or_default(),
        d.code,
        d.message
    )
}
