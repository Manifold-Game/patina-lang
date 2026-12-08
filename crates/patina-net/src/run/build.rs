//! A net program's script to a checked, linked mod, and to what the interpreter tier
//! lowers: the compiler's database over the net host's backend.

use std::sync::Arc;

use patina_backend::{HostBackend, Linked, ShapeLedger};
use patina_db::{Analysis, Db};
use patina_link::generic::GenericLinked;
use patina_sema::{Diagnostic, UnitSig};

use crate::NetHost;

/// The id a net program's mod is built with: what its tables and keys are named by.
pub const MOD_ID: &str = "net";

/// A net program, built and checked.
pub struct Built {
    /// The component and its core module.
    pub linked: Linked,
    /// The mod's parts, whose handlers say what the runner runs and when.
    pub units: Vec<UnitSig>,
    /// What the database's front end made of it: what the interpreter tier lowers.
    pub analysis: Arc<Analysis>,
}

/// A database over the net host with `text` as the mod's one script.
fn db(text: &str) -> Db {
    let mut db = Db::new(NetHost.backend() as Arc<dyn HostBackend>);
    db.set_file("scripts/main.pta", text.to_string());
    db
}

/// `text` built and checked as one mod ([`MOD_ID`]). Fails with the build's
/// diagnostics, `render` writing them, when one is an error.
pub fn build(text: &str, render: &dyn Fn(&str, &[Diagnostic]) -> String) -> Result<Built, String> {
    let build = db(text).build(MOD_ID, &ShapeLedger::default());
    let linked = match build.linked {
        Some(l) if !build.has_errors() => l,
        _ => return Err(render(text, &build.diagnostics)),
    };
    let units = GenericLinked::of(&linked)
        .map(|g| g.units.clone())
        .unwrap_or_default();
    let mut checker = db(text);
    checker.set_keep_analysis(true);
    let checked = checker.check(MOD_ID, &ShapeLedger::default());
    if checked.has_errors() {
        return Err(render(text, &checked.diagnostics));
    }
    let analysis = checker.analysis().ok_or("the check kept nothing")?;
    Ok(Built {
        linked,
        units,
        analysis,
    })
}
