//! What the language reference found the compiler saying wrong (reference-1,
//! 2026-11-20; decisions.md's "Still open"): words that didn't match what a code is
//! raised for, quick fixes that gave code that doesn't build, codes that never came
//! first (P0470, P0471, P0812), and P0990 on a failing call's `Entity` success. Each
//! test builds the mistake and reads what is said now. Without an engine each passes
//! without building (`review_driver_support/engine.rs`).

mod review_sema_support;
use review_sema_support::{Out, alone, assets, backend, probe};

/// Build `script` beside the block definition `def` (`assets/blocks/<name>.block.ron`).
fn with_block(script: &str, def: &str) -> Option<Out> {
    use patina_manifold::{assets as host_assets, block_defs};
    let backend = backend()?;
    let mut db = patina_db::Db::new(backend);
    let mut known = assets();
    known.add_block(block_defs::read("assets/blocks/sprout.block.ron", def).expect("a definition"));
    host_assets::finish(&mut known);
    db.set_assets(known);
    db.set_uses(vec!["build.state".to_string()]);
    db.set_file("scripts/p.pta", script.to_string());
    let build = db.build("game", &Default::default());
    Some(Out { db, build })
}

const SPROUT: &str = r#"Block(
    name: "game:sprout",
    properties: [
        (name: "stage", kind: Int(min: 0, max: 4), default: 0),
    ],
)"#;

const BELFRY: &str = "component Belfry {
    var ringing: Task? = none

    fn ring(times: int) {
        wait 1s
    }

    fn count_ropes() -> int {
        wait 1s
        return 3
    }

    on use(by: Player) {
        ringing = start ring(count_ropes())
    }
}
";

#[test]
fn p0806_names_a_started_calls_arguments_not_handlers() {
    // It said "a handler can't wait in this compiler yet", though a handler whose
    // code waits runs as a task: what it refuses is a wait among a started call's
    // arguments, worked out before the task starts.
    let Some(o) = alone(BELFRY) else { return };
    let e = &o.errors()[0];
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0806", 14, "count_ropes()")
    );
    assert_eq!(
        e.message,
        "`count_ropes` waits, and a started call's arguments are worked out before its task starts: they can't wait"
    );
    assert_eq!(e.help, "make the waiting call inside the started function");
}

#[test]
fn p0806_in_a_timer_names_the_started_calls_arguments_too() {
    let Some(o) = alone(&BELFRY.replace("on use(by: Player)", "on every 2s")) else {
        return;
    };
    let e = &o.errors()[0];
    assert_eq!((e.code, e.token.as_str()), ("P0806", "count_ropes()"));
    assert!(e.message.contains("a started call's arguments"), "{e:#?}");
}

#[test]
fn a_handler_and_a_timer_whose_own_code_waits_build() {
    let Some(o) = alone(
        "component Bell {
    var rung = 0

    on use(by: Player) {
        wait 1s
        rung += 1
    }

    on every 5s {
        wait 1s
        rung += 1
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn p0806_on_a_blocks_timer_says_it_isnt_built() {
    let Some(o) = with_block(
        "block Sprout {
    on every 8s {
        wait 1s
        block.stage = 1
    }
}
",
        SPROUT,
    ) else {
        return;
    };
    let e = &o.errors()[0];
    assert_eq!((e.code, e.line), ("P0806", 3), "{e:#?}");
    assert_eq!(
        e.message,
        "`wait` pauses here, and a block's timer can't wait in this compiler yet"
    );
}

#[test]
fn a_wait_in_editor_code_is_p0951_alone() {
    // P0806 came first, saying a handler can't wait "in this compiler yet": editor
    // code never waits, and P0951 says so.
    let Some(o) = alone(
        "component Hinge {
    let pivot = entity.model.part(\"hinge\")
}

gizmo for Hinge {
    on draw(selected: bool) {
        wait 1s
        draw.label(\"hinge\", at: pivot.position)
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0951", 7), "{e:#?}");
}

#[test]
fn p0853_names_the_sync_events_client_code_hears() {
    // It said client code hears only `on frame`; it hears the `sync` events of what
    // it needs too.
    let Some(o) = alone(
        "component Hero {
    sync var level = 1
}

client component Halo {
    needs hero: Hero
    var glow = 0

    on tick {
        glow += 1
    }
}

client component Spark {
    needs hero: Hero

    on use(by: Player) {
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.message.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "P0853",
                9,
                "client code hears `on frame` and the `sync` events of what it needs, not `on tick`"
            ),
            (
                "P0853",
                17,
                "client code hears `on frame` and the `sync` events of what it needs, not `on use`"
            )
        ],
        "{e:#?}"
    );
}

#[test]
fn p0508_on_press_asks_for_the_action_key_and_offers_it() {
    // It said `press` takes a name for each value it gives: `press` takes the action
    // it hears, as its key.
    let Some(o) = alone(
        "component Caster {
    var casts = 0

    on press(\"game:cast\") {
        casts += 1
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0508", 4));
    assert_eq!(
        e.message,
        "`press` hears the input action written here as its key, `@game:cast`, not a value"
    );
    assert_eq!(e.fix, "Use @game:cast");
    assert!(
        o.fixed().contains("on press(@game:cast) {"),
        "{}",
        o.fixed()
    );
}

#[test]
fn p0508_elsewhere_still_asks_for_names() {
    let Some(o) = alone(
        "component Baker {
    var loaves = 0

    on picked_up(@base:bread) {
        loaves += 1
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        (
            "P0508",
            "`picked_up` takes a name for each value it gives here, not a value"
        )
    );
}

#[test]
fn p0328_says_what_text_takes_and_how_to_show_the_rest() {
    // It said "this compiler puts ints and text in text", though strings, enum
    // cases, angles, moments and times of day go in too.
    let Some(o) = alone(
        "component Gauge {
    var height = 1.5
    var left = 3s
    var lit = false

    on use(by: Player) {
        by.tell(\"{height}\")
        by.tell(\"{left}\")
        by.tell(\"{lit}\")
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.help.as_str()))
        .collect();
    // A float and a time are written for each reader now (C11; screens-text-1): a
    // bool never is (the owner's decision, 2026-12-04).
    assert_eq!(
        got,
        [(
            "P0328",
            9,
            "a yes or no is never shown in text, so each reader reads words the mod chose (the owner's decision of 2026-12-04, decisions.md): choose them with the value, `if x { \"open\" } else { \"shut\" }`"
        )],
        "{e:#?}"
    );
    assert_eq!(
        e[0].message,
        "text shows ints, floats, times, distances, speeds, accelerations, rates, strings, text, enum cases, angles, moments, times of day and actions, but this is a bool"
    );
}

#[test]
fn p0324_on_a_time_offers_units_a_time_takes() {
    // Its help offered `20t`, a time in ticks, which is refused (P0902).
    let Some(o) = alone(
        "component Fuse {
    var left = 5s

    on use(by: Player) {
        left += 30
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.fix.as_str()),
        ("P0324", 5, "Change to 30s")
    );
    assert_eq!(
        e.help,
        "Write `30s`, `30min` or `30ms`. Only `0` works without a unit."
    );
}

#[test]
fn p0306_is_a_compound_assignments_wrong_type_on_any_var() {
    // It was raised on an `int` only: on a float or a quantity the same mistake was
    // P0301 or P0311. A number written without its unit is still P0324, with the unit.
    let Some(o) = alone(
        "component Gauge {
    var height = 1.5
    var reach = 2m
    var clicks = 0

    on use(by: Player) {
        height += \"a\"
        reach += 5s
        reach -= 5
        clicks += \"a\"
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e.iter().map(|e| (e.code, e.line)).collect();
    assert_eq!(
        got,
        [("P0306", 7), ("P0306", 8), ("P0324", 9), ("P0306", 10)],
        "{e:#?}"
    );
    assert!(
        e[0].message
            .starts_with("`height` is a float, so `+=` needs a float, but this is"),
        "{e:#?}"
    );
    assert_eq!(
        e[1].message,
        "`reach` is a distance, so `+=` needs a distance, but this is a time"
    );
    assert_eq!(e[2].fix, "Change to 5m");
}

#[test]
fn p0405_offers_the_name_in_snake_case() {
    // Its fix lowercased the whole name: `MaxHeight` became `maxheight`.
    let Some(o) = alone(
        "component Tower {
    var MaxHeight = 1
    var HTTPPort = 2
    var X = 3
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e.iter().map(|e| (e.code, e.fix.as_str())).collect();
    assert_eq!(
        got,
        [
            ("P0405", "rename it `max_height`"),
            ("P0405", "rename it `http_port`"),
            ("P0405", "rename it `x`")
        ],
        "{e:#?}"
    );
    assert!(o.fixed().contains("var max_height = 1"), "{}", o.fixed());
}

#[test]
fn p0946s_fix_gives_a_stroke_call_that_builds() {
    // Its fix swapped `world.set_block` for `edit.set` and kept `to:`, which gave
    // P0316: `edit.set`'s block is `block:`.
    let src = "brush Glaze {
    on stroke(area: BrushArea) {
        for spot in area.cells {
            world.set_block(spot, to: @base:glass)
        }
    }
}
";
    let Some(o) = alone(src) else { return };
    let e = o.only();
    assert_eq!((e.code, e.fix.as_str()), ("P0946", "Use edit.set"));
    let fixed = o.fixed();
    assert!(
        fixed.contains("edit.set(spot, block: @base:glass)"),
        "{fixed}"
    );
    alone(&fixed).expect("an engine").clean();
}

#[test]
fn p0946s_fix_of_a_break_is_a_clear() {
    let src = "brush Clearing {
    on stroke(area: BrushArea) {
        for spot in area.cells {
            world.break_block(spot, drops: false)
        }
    }
}
";
    let Some(o) = alone(src) else { return };
    let e = o.only();
    assert_eq!((e.code, e.fix.as_str()), ("P0946", "Use edit.clear"));
    let fixed = o.fixed();
    assert!(fixed.contains("edit.clear(spot)\n"), "{fixed}");
    alone(&fixed).expect("an engine").clean();
}

#[test]
fn p0471_comes_first_for_a_timer_set_from_a_function() {
    // P0475 ("could not work out how often") came first at the same place.
    let Some(o) = with_block(
        "block Sprout {
    fn pace() -> time {
        return 8s
    }

    on every pace() {
        block.stage = 1
    }
}
",
        SPROUT,
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0471", 6, "pace"),
        "{e:#?}"
    );
}

#[test]
fn p0470_comes_first_for_a_chance_out_of_range() {
    // P0475 came first for a literal chance past 1, and for a setting's.
    let Some(o) = with_block(
        "block Sprout {
    let odds = 2.0

    on every 1s, chance: 1.5 {
        block.stage = 1
    }

    on every 2s, chance: odds {
        block.stage = 2
    }
}
",
        SPROUT,
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(got, [("P0470", 4, "1.5"), ("P0470", 8, "odds")], "{e:#?}");
}

#[test]
fn p0470_for_an_int_chance_is_still_said_once() {
    let Some(o) = with_block(
        "block Sprout {
    let odds = 1

    on every 1s, chance: odds {
        block.stage = 1
    }
}
",
        SPROUT,
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.token.as_str()), ("P0470", "odds"));
}

#[test]
fn p0812_comes_first_for_a_started_function_that_can_fail() {
    // P0703 (the failure isn't handled) came first at the same place.
    let Some(o) = probe(
        "component Lift {
    var rising: Task? = none

    fn rise() fails Oops {
        fail .bad
    }

    on use(by: Player) {
        rising = start rise()
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    assert_eq!((e[0].code, e[0].line), ("P0812", 9), "{e:#?}");
    assert!(e.iter().all(|e| e.code != "P0703"), "{e:#?}");
}

const SUMMONER: &str = "component Summoner {
    fn find(by: Player) -> Entity fails Oops {
        if let e = by.entity_within(5m) {
            return e
        }
        fail .bad
    }

    on use(by: Player) {
        if let e = find(by) {
            e.despawn()
        } else {
            by.tell(\"Nothing near.\")
        }
    }
}
";

#[test]
fn p0990_an_entity_success_bound_by_if_let_builds() {
    // The module was invalid (an i32 where an i64 was wanted): the call's status was
    // asked whose body it was, as an entity matched as a player is.
    let Some(o) = probe(SUMMONER) else { return };
    o.clean();
}

#[test]
fn p0990_an_entity_success_matched_builds() {
    let src = SUMMONER.replace(
        "if let e = find(by) {
            e.despawn()
        } else {
            by.tell(\"Nothing near.\")
        }",
        "match find(by) {
            e: Entity => e.despawn()
            .bad => by.tell(\"Nothing near.\")
            else => {}
        }",
    );
    let Some(o) = probe(&src) else { return };
    o.clean();
}

#[test]
fn a_waiting_call_in_a_started_calls_arguments_is_refused_in_a_function_too() {
    // A function's code may wait, but not inside an argument (P0811): the started
    // call's arguments are no place for a wait anywhere, so nothing builds that would
    // reach one at run time.
    let Some(o) = alone(&BELFRY.replace(
        "on use(by: Player) {
        ringing = start ring(count_ropes())
    }",
        "fn go() {
        ringing = start ring(count_ropes())
    }

    on use(by: Player) {
        go()
    }",
    )) else {
        return;
    };
    let e = o.errors();
    assert!(!e.is_empty(), "it doesn't build");
    assert!(
        e.iter()
            .all(|e| e.token == "count_ropes()" && e.code == "P0811"),
        "{e:#?}"
    );
}
