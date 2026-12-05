//! Mod names are reserved [X1]: a name code reads bare (a local, a parameter, a var,
//! a setting, a function, a `needs` name, an event) is never the mod's own name nor
//! a dependency's as code writes it (`base_logic` for `base-logic`), since
//! `base_logic.Zone` names that mod's type. P0232. A field, a case and a label may
//! be any word (docs/decisions.md, "A mod is one namespace across its files").
//!
//! Without an engine each test passes without building
//! (`review_driver_support/engine.rs`).

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use review_backend_support::*;

/// Build mod `id` from `files` against nothing, and give its surface.
fn provider(backend: &Arc<Backend>, id: &str, files: &[(&str, &str)]) -> patina_sema::Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    for (path, text) in files {
        db.set_file(&format!("scripts/{path}"), text.to_string());
    }
    let b = db.build(id, &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{id} builds: {errors:#?}");
    db.interface(id)
}

/// Build the dependent `game` from `text`, against `surfaces`.
fn dependent(backend: &Arc<Backend>, text: &str, surfaces: Vec<patina_sema::Interface>) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.build(MOD, &Default::default())
}

/// Each error's code, line (from 1) and message.
fn errors(b: &Build, text: &str) -> Vec<(&'static str, usize, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            let line = text[..d.range.start as usize].matches('\n').count() + 1;
            (d.code, line, d.message.clone())
        })
        .collect()
}

const LOGIC: &str = "pub component Zone {
    pub var inside = 0
}
";

fn logic(backend: &Arc<Backend>) -> patina_sema::Interface {
    provider(backend, "base-logic", &[("zone.pta", LOGIC)])
}

/// Every name code reads bare refuses a dependency's name, as code writes it.
#[test]
fn a_name_code_reads_bare_is_no_dependencys_name() {
    let Some(backend) = backend() else { return };
    let src = "component Setting {
    let base_logic = 2
}
component Var {
    var base_logic = 0
}
component Function {
    fn base_logic() -> int => 1
}
component Parameter {
    fn open(base_logic: int) -> int => 2
}
component Handler {
    on use(base_logic: Player) {}
}
component Local {
    var count = 0
    on use(by: Player) {
        let base_logic = 3
        count += base_logic
    }
}
component Needs {
    needs base_logic: Setting
}
component Event {
    event base_logic
}
";
    let b = dependent(&backend, src, vec![logic(&backend)]);
    let errs = errors(&b, src);
    let p0232: Vec<usize> = errs
        .iter()
        .filter(|(c, _, _)| *c == "P0232")
        .map(|(_, l, _)| *l)
        .collect();
    assert_eq!(p0232, vec![2, 5, 8, 11, 14, 19, 24, 27], "{errs:#?}");
    let said = errs.iter().find(|(c, _, _)| *c == "P0232").unwrap();
    assert_eq!(
        said.2,
        "`base_logic` is the name of `base-logic`, a mod this one depends on, and code names its things by it (`base_logic.…`)"
    );
}

/// The mod's own name is reserved too: `game.Gate` names its own component.
#[test]
fn the_mods_own_name_is_reserved() {
    let Some(backend) = backend() else { return };
    let src = "component Gate {
    var count = 0

    on use(by: Player) {
        let game = 3
        count += game
    }
}
";
    let b = build(&backend, &[("game.pta", src)]);
    let errs = errors(&b, src);
    assert_eq!(errs.len(), 1, "{errs:#?}");
    assert_eq!(errs[0].0, "P0232");
    assert_eq!(errs[0].1, 5);
    assert_eq!(
        errs[0].2,
        "`game` is this mod's own name, which code uses to name its things (`game.…`)"
    );
}

/// A field, a case, an event's value and a label are read after a `.` or written
/// beside a value: any word, a mod's name among them. A name no mod has builds as
/// before, and so does a mod's name with more to it.
#[test]
fn a_field_a_case_and_a_label_may_be_a_mods_name() {
    let Some(backend) = backend() else { return };
    let src = "enum Source { base_logic, other }

struct Origin {
    base_logic: int
}

component Gate {
    var count = 0
    var base_logics = 0
    event opened(base_logic: int)

    fn add(to amount: int) -> int => amount + 1

    on use(by: Player) {
        let o = Origin(base_logic: 2)
        let s = Source.base_logic
        if s == .base_logic {
            count += o.base_logic + add(to: 1)
        }
        emit opened(base_logic: 1)
    }
}
";
    let b = dependent(&backend, src, vec![logic(&backend)]);
    assert_eq!(errors(&b, src), vec![]);
}
