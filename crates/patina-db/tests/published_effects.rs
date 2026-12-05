//! A release's interface says what each `pub fn` reads and changes [X6; Q40, the
//! owner's decision, 2026-12-05]: the compiler works it out, and writes it on a
//! comment line just above the function in `.patina/interface.pta`. A dependent
//! builds against the surface without it. Without an engine each test passes
//! without building.

mod review_sema_support;
use patina_db::Db;
use review_sema_support::{assets, backend};

const GAUGE: &str = "pub component Gauge {
    var level = 0
    var peak = 0
    let most = 10
    pub event filled(by: int)

    pub fn level_now() -> int => level

    pub fn fill(n: int) {
        level += n
        bump()
    }

    fn bump() {
        if level > peak {
            peak = level
            emit filled(by: level)
        }
    }

    pub fn roll() -> int {
        return random(in: 0..most)
    }

    pub fn where_it_is(e: Entity) -> Vec3 => e.position

    pub fn idle() {
    }
}
";

fn published() -> Option<String> {
    let backend = backend()?;
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_file("scripts/gauge.pta", GAUGE.to_string());
    let built = db.build("gauges", &Default::default());
    assert!(!built.has_errors(), "{:#?}", built.diagnostics);
    Some(db.published_interface("gauges").text)
}

#[test]
fn each_pub_fn_is_said_to_read_and_change_what_its_body_and_its_calls_do() {
    let Some(text) = published() else { return };
    let said = patina_sema::effects::said(&text);
    let of = |f: &str| {
        said.get(&("Gauge".to_string(), f.to_string()))
            .cloned()
            .unwrap_or_else(|| panic!("no line for {f} in\n{text}"))
    };
    assert_eq!(of("level_now"), "// reads level; changes nothing");
    // What `bump` does, `fill` does: it calls it.
    assert_eq!(
        of("fill"),
        "// reads level, peak; changes event filled, level, peak"
    );
    assert_eq!(of("roll"), "// reads most, random; changes nothing");
    assert_eq!(
        of("where_it_is"),
        "// reads Entity.position; changes nothing"
    );
    assert_eq!(of("idle"), "// reads nothing; changes nothing");
    // A private function has no line: it is not on the surface.
    assert!(!said.contains_key(&("Gauge".to_string(), "bump".to_string())));
    // The line sits just above its function.
    assert!(
        text.contains("    // reads level; changes nothing\n    pub fn level_now() -> int"),
        "{text}"
    );
}

#[test]
fn a_dependent_builds_against_the_surface_without_the_lines() {
    let Some(backend) = backend() else { return };
    let mut dep = Db::new(backend.clone());
    dep.set_assets(assets());
    dep.set_file("scripts/gauge.pta", GAUGE.to_string());
    let plain = dep.interface("gauges");
    assert!(
        !plain.text.contains(patina_sema::effects::READS),
        "{}",
        plain.text
    );
    let published = dep.published_interface("gauges");
    assert!(published.text.contains(patina_sema::effects::READS));
    // The published text is still a surface a dependent can build against.
    let mut db = Db::new(backend);
    db.set_assets(assets());
    db.set_interfaces(vec![published]);
    db.set_file(
        "scripts/reader.pta",
        "component Reader {
    var seen = 0
    on use(by: Player with Gauge) {
        seen = by.Gauge.level_now()
        by.Gauge.fill(n: 2)
    }
}
"
        .to_string(),
    );
    let out = db.build("reader", &Default::default());
    assert!(!out.has_errors(), "{:?}", out.diagnostics);
}
