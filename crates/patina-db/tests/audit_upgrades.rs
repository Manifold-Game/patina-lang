//! An upgrade runs without the world: it can't read what is in it or draw from its
//! seed (P0966) [O5] (independent audit, 2026-12-05, finding 6). Without an engine
//! each test passes without building.

mod review_sema_support;
use review_sema_support::alone;

#[test]
fn an_upgrade_cant_read_the_world_or_its_seed() {
    for (value, what) in [
        ("world.count(Belt)", "an upgrade can't reach the world"),
        ("world.all(Belt).count", "an upgrade can't reach the world"),
        (
            "random(in: 1..3)",
            "an upgrade can't draw from the world's seed",
        ),
    ] {
        let src = format!(
            "component Belt {{
    var speed = 1

    upgrade(old) {{
        speed = {value}
    }}
}}
"
        );
        let Some(o) = alone(&src) else { return };
        let e = o.only();
        assert_eq!(
            (e.code, e.line, e.message.as_str()),
            ("P0966", 5, what),
            "{value}"
        );
    }
}
