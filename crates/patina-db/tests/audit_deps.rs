//! Names of dependencies the independent audit (2026-12-05) found mishandled: an
//! optional dependency's component in a `with` outside `if mod` (P0621, finding 4),
//! an enum case named by its mod or `engine.` as a starting value or a setting's
//! default, a component named by its mod in a `with` (finding 9), and a dependency's
//! var read in a glue mod's `extend` (finding 11) [X1, X3, X5].
//! Without an engine each test passes without building.

mod review_sema_support;
use patina_db::Db;
use patina_sema::Interface;
use review_sema_support::{Out, assets, backend};

const PUMPS: &str = "pub enum Element { fire, frost, storm }
pub struct Pos { x: int, y: int = 0 }
pub component Purse {
    var coins = 0
    pub var visits = 0
    pub fn add(count: int) {
        coins += count
        visits += 1
    }
}
";

const ZONES: &str = "pub enum Kind { big, small }
pub component Zone {
    var n = 0
    pub fn poke() {
        n += 1
    }
}
";

/// The surface of mod `id` built from `src`.
fn surface(id: &str, src: &str) -> Option<Interface> {
    let backend = backend()?;
    let mut dep = Db::new(backend);
    dep.set_assets(assets());
    dep.set_file("scripts/dep.pta", src.to_string());
    Some(dep.interface(id))
}

/// Mod `game`, depending on `deps` (each optional or not), built from `src`.
fn game(src: &str, deps: &[(&str, &str, bool)]) -> Option<Out> {
    let backend = backend()?;
    let mut surfaces = Vec::new();
    let mut optional = std::collections::BTreeSet::new();
    for (id, dep_src, is_optional) in deps {
        surfaces.push(surface(id, dep_src)?);
        if *is_optional {
            optional.insert(id.to_string());
        }
    }
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_interfaces(surfaces);
    db.set_optional_deps(optional);
    db.set_file("scripts/game.pta", src.to_string());
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

fn said(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn an_optional_dependencys_component_in_a_with_is_inside_if_mod_only() {
    let Some(o) = game(
        "component Gauge {
    var n = 0

    on use(by: Player with Purse) {
        by.Purse.add(1)
    }

    fn look(p: Player) {
        if let q: Player with Purse = p {
            n = 1
        }
    }
}
",
        &[("pumps", PUMPS, true)],
    ) else {
        return;
    };
    let got = said(&o);
    assert!(!got.is_empty(), "it built");
    assert!(
        got.iter().all(|(c, _, t)| *c == "P0621" && t == "Purse"),
        "{got:#?}"
    );
    assert!(got.iter().any(|(_, l, _)| *l == 4), "{got:#?}");
    assert!(got.iter().any(|(_, l, _)| *l == 9), "{got:#?}");
}

#[test]
fn an_enum_case_named_by_its_mod_or_the_engine_is_a_starting_value() {
    let Some(o) = game(
        "enum Style { loud, quiet }
struct Pos { a: int }

component Herald {
    let mine = Style.loud
    let theirs = engine.Style.hint
    var e = pumps.Element.storm
    var z: base_logic2.Kind = base_logic2.Kind.big
    var n = 0

    on use(by: Player with pumps.Purse) {
        by.tell(\"Hi\", as: engine.Style.title)
        let own = Pos(a: 1)
        let theirs_pos = pumps.Pos(x: 1)
        n = own.a + theirs_pos.x
        for p in world.all(pumps.Purse) {
            p.Purse.add(1)
        }
    }
}
",
        &[("pumps", PUMPS, false), ("base-logic2", ZONES, false)],
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn a_starting_value_naming_a_mod_that_is_no_dependency_is_p0608() {
    let Some(o) = game(
        "component Staff {
    var e = pumps.Element.frost
}
",
        &[],
    ) else {
        return;
    };
    assert_eq!(said(&o), [("P0608", 2, "pumps".to_string())]);
}

/// A dependency's `pub var`, read in a glue mod's `extend`, computes only: a trait
/// function promising nothing but a value is answered by a read (finding 11) [X3].
#[test]
fn a_glue_extend_reads_a_dependencys_pub_var() {
    let Some(o) = game(
        "pub trait Watched {
    fn level() -> int
}

extend Purse: Watched {
    fn level() -> int => self.visits
}

component Watcher {
    var total = 0

    on use(by: Player) {
        for w in world.all(Watched) {
            total += w.level()
        }
    }
}
",
        &[("pumps", PUMPS, false)],
    ) else {
        return;
    };
    o.clean();
}
