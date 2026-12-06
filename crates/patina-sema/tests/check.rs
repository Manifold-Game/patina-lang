//! The checker over small sources, against a test prelude shaped like a host's.

use patina_sema::{Assets, Diagnostic, HostPrelude, ItemCx, Ty, check_handler, file_items};
use patina_syntax::{LineIndex, ast, parse_file};

/// Manifold's surface profile: the words the sources here are written in.
fn surface() -> patina_sema::surface::SurfaceProfile {
    patina_sema::surface::SurfaceProfile::parse(include_str!(
        "../../patina-manifold/prelude/surface.json"
    ))
    .expect("Manifold's surface profile reads")
}

fn prelude() -> HostPrelude {
    let (p, diags) = patina_sema::prelude::read(
        "host event use(user: Entity) = \"Entity.interacted\"\n\
         host fn Player.tell(message: text) = \"Player.tell\"\n",
        &surface(),
    );
    assert!(diags.is_empty(), "{diags:?}");
    p
}

/// Every diagnostic, items first, as `(line, code, message)`.
fn check(src: &str) -> (Vec<(u32, &'static str, String)>, Vec<Diagnostic>) {
    let parse = parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let p = prelude();
    let assets = Assets::default();
    let items = file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src,
            amounts: &[],
            file: "",
        },
    );
    let mut all = items.diagnostics.clone();
    let sf = ast::SourceFile::cast(&parse.tree).unwrap();
    for (comp_sig, comp) in items.components.iter().zip(
        patina_sema::surface::Words(&surface())
            .items(sf, patina_sema::surface::KindClass::Attached),
    ) {
        let members: Vec<_> = comp.members().collect();
        for h in &comp_sig.handlers {
            let ast::Member::Handler(syntax) = members[h.member_index] else {
                panic!()
            };
            let checked = check_handler(comp_sig, h, syntax, &p);
            all.extend(checked.diagnostics);
        }
    }
    let ix = LineIndex::new(src);
    (
        all.iter()
            .map(|d| (ix.line_col(d.range.start).line, d.code, d.message.clone()))
            .collect(),
        all,
    )
}

const COUNTER: &str = "component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
        let lap = clicks % 10 == 0
        if lap {
            by.tell(\"Ten more!\")
        }
    }
}
";

#[test]
fn the_counter_checks() {
    let (d, _) = check(COUNTER);
    assert!(d.is_empty(), "{d:?}");
    let parse = parse_file(COUNTER);
    let p = prelude();
    let assets = Assets::default();
    let items = file_items(
        "scripts/t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &p,
            assets: &assets,
            src: COUNTER,
            amounts: &[],
            file: "",
        },
    );
    let c = &items.components[0];
    assert_eq!(c.vars[0].ty, Ty::Int);
    assert_eq!(c.handlers[0].params[0].ty, Ty::Player);
    assert_eq!(c.handlers[0].params[0].filter, Some(Ty::Player));
}

#[test]
fn adding_a_string_to_an_int_points_at_the_string() {
    let src = COUNTER.replace("clicks += 1", "clicks += \"a\"");
    let (d, all) = check(&src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].0, 5);
    assert_eq!(d[0].1, "P0306");
    let at = &src[all[0].range.start as usize..all[0].range.end as usize];
    assert_eq!(at, "\"a\"");
}

#[test]
fn a_misspelled_event_offers_the_right_one() {
    let (d, all) = check(&COUNTER.replace("on use(", "on uze("));
    assert_eq!(d[0].1, "P0501");
    assert_eq!(all[0].fixes[0].edits[0].insert, "use");
}

#[test]
fn self_dot_is_refused_and_members_are_bare() {
    let (d, _) = check(&COUNTER.replace("clicks += 1", "self.clicks += 1"));
    assert!(d.iter().any(|x| x.1 == "P0310" || x.1 == "P0204"), "{d:?}");
}

#[test]
fn a_local_may_not_reuse_a_member_name() {
    let (d, _) = check(&COUNTER.replace("let lap =", "let clicks ="));
    assert!(d.iter().any(|x| x.1 == "P0202"), "{d:?}");
}

#[test]
fn a_misspelled_function_offers_the_right_one() {
    let (d, all) = check(&COUNTER.replace("by.tell(", "by.tel("));
    assert_eq!(d[0].1, "P0206");
    assert_eq!(all[0].fixes[0].edits[0].insert, "tell");
}

#[test]
fn exact_division_is_not_whole_number_division() {
    // `/` divides exactly (`7 / 2` is 3.5: decisions B8; review call G), so the
    // mistake is a `/` whose result must be an int. (Before the review's S9 fix this
    // test had `clicks / 10 == 0`, which the stopgap refused and B8 allows.)
    let (d, all) = check(&COUNTER.replace("clicks += 1", "clicks = clicks / 10"));
    assert_eq!(d[0].1, "P0304");
    assert_eq!(all[0].fixes[0].edits[0].insert, "div");
}

/// A whole-number literal beside a float takes it (B8, call G), and the float may be
/// an exact division: `1 + clicks / 2` is a float, not a `/` that should be `div`
/// (found by the fuzzer, `crates/patina-fuzz`).
#[test]
fn a_literal_int_beside_an_exact_division_is_a_float() {
    let (d, _) = check(&COUNTER.replace(
        "clicks += 1",
        "if 1 + clicks / 2 > 3.0 { clicks += 1 }
        if 2 - clicks / 4 < 0.5 { clicks += 1 }",
    ));
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn conditions_are_bools() {
    let (d, _) = check(&COUNTER.replace("if lap {", "if clicks {"));
    assert_eq!(d[0].1, "P0301");
    assert_eq!(d[0].0, 7);
}

#[test]
fn component_names_are_capitalized() {
    let (d, _) = check(&COUNTER.replace("component Counter", "component counter"));
    assert_eq!(d[0].1, "P0401");
}

#[test]
fn a_block_is_typed_from_its_definition() {
    // A block is read as a component is, and typed from its definition [B2]: a
    // mod with none for it is told where its blocks are listed.
    let src = "block Nightbloom {\n    on every 8min {\n        return\n    }\n}\n";
    let (d, all) = check(src);
    assert_eq!(d[0].1, "P0453", "{d:?}");
    assert_eq!(
        d[0].2,
        "there is no block `nightbloom` in this mod's definitions (data/declarations/blocks.ron)"
    );
    let r = all[0].range;
    assert_eq!(&src[r.start as usize..r.end as usize], "Nightbloom");
}

#[test]
fn a_components_timer_runs_exactly() {
    // `~` and `chance:` are a block's timers' [B4]; a component's run exactly [T5].
    for (src, at) in [
        (
            "component C {\n    on every ~8min {\n        return\n    }\n}\n",
            "~",
        ),
        (
            "component C {\n    on every 20t, chance: 0.05 {\n        return\n    }\n}\n",
            ", chance: 0.05",
        ),
    ] {
        let (d, all) = check(src);
        assert_eq!(d[0].1, "P0451", "{src}");
        assert_eq!(
            d[0].2,
            "a component's `on every` runs exactly: `~` and `chance:` are for a block's timers"
        );
        let r = all[0].range;
        assert_eq!(&src[r.start as usize..r.end as usize], at);
    }
}

/// A countdown that schedules its next step, as `03-minigame/compare/nowait.pta`
/// does: the option M2 rejected for `wait`.
const SCHEDULED: &str = "component Countdown {
    on use(by: Player) {
        after(7s, then: say_three)
    }

    fn say_three() {
    }
}
";

#[test]
fn a_scheduled_call_is_taught_as_a_wait() {
    let (d, all) = check(SCHEDULED);
    assert_eq!(
        d,
        vec![(
            3,
            "P0861",
            "Patina doesn't schedule calls: code waits where it stands".to_string()
        )],
        "one error, at `after`; the function handed over is part of it"
    );
    let at = &SCHEDULED[all[0].range.start as usize..all[0].range.end as usize];
    assert_eq!(at, "after");
    assert_eq!(
        all[0].help.as_deref(),
        Some(
            "write `wait 7s` and the steps after it, in one function; `start` that function to run it alongside"
        )
    );
    // The other arguments are still checked.
    let (d, _) = check(&SCHEDULED.replace("7s", "seconds"));
    assert_eq!(
        d.iter().map(|x| x.1).collect::<Vec<_>>(),
        ["P0861", "P0203"],
        "{d:?}"
    );
}

#[test]
fn a_components_own_after_is_an_ordinary_call() {
    let src = SCHEDULED
        .replace("after(7s, then: say_three)", "after()")
        .replace("fn say_three() {", "fn after() {");
    let (d, _) = check(&src);
    assert!(d.is_empty(), "{d:?}");
}

#[test]
fn a_functions_name_as_a_value_says_to_call_it() {
    let src = SCHEDULED.replace("after(7s, then: say_three)", "let next = say_three");
    let (d, all) = check(&src);
    assert_eq!(
        d,
        vec![(
            3,
            "P0224",
            "`say_three` is a function: call it with `say_three()`".to_string()
        )]
    );
    assert_eq!(all[0].fixes[0].edits[0].insert, "say_three()");
    // One that takes something is shown with its parentheses open, and not fixed.
    let src = src.replace("fn say_three() {", "fn say_three(who: Player) {");
    let (d, all) = check(&src);
    assert_eq!(
        d[0].2, "`say_three` is a function: call it with `say_three(…)`",
        "{d:?}"
    );
    assert!(all[0].fixes.is_empty());
}

/// D51: a handler checked alone (`check_handler`) skipped the mod's own checks, so
/// what `needs` names went unchecked.
#[test]
fn a_handler_checked_alone_has_its_mods_checks() {
    let (d, _) = check(
        "component Door {
    needs x: Nope
    on use(by: Player) {
        return
    }
}
",
    );
    let p0210: Vec<_> = d.iter().filter(|(_, c, _)| *c == "P0210").collect();
    assert_eq!(p0210.len(), 1, "{d:?}");
    assert_eq!(p0210[0].2, "there is no component `Nope`");
}

/// D61: moving a diagnostic before the file's start asserted in a debug build; it
/// is `None`, which the database reports as a compiler bug.
#[test]
fn a_diagnostic_moved_before_the_file_is_none() {
    use patina_syntax::TextRange;
    let d = Diagnostic::error("P0101", TextRange::new(2, 5), "x");
    assert!(d.clone().shifted(-3).is_none());
    assert_eq!(d.shifted(-2).map(|d| d.range), Some(TextRange::new(0, 3)));
}

/// A quantity times its own kind is squared, adds, compares and scales as its kind
/// does, and `sqrt` of it is its kind again; `atan2` of two of one unit is an angle
/// [P7; the owner's decision, 2026-12-05].
#[test]
fn a_quantity_times_its_kind_is_squared_and_sqrt_gives_it_back() {
    let src = "component Tape {
    var reach = 0m
    var heading = 0deg
    var turns = 0.0

    on use(by: Player) {
        let dx = 3m
        let dz = 4m
        let area = dx * dx + dz * dz * 2
        if area > 1m * 1m {
            reach = sqrt(area) + area / dx
        }
        heading = atan2(dz, dx) + atan2(area, area)
        turns = area / (1m * 1m)
    }
}
";
    let (d, _) = check(src);
    assert!(d.is_empty(), "{d:?}");
    // What `sqrt` gives of a squared distance is a distance, no number.
    let (d, _) = check(&src.replace("turns = area / (1m * 1m)", "turns = sqrt(area)"));
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].1, "P0301", "{d:?}");
    assert!(d[0].2.contains("this is a distance"), "{d:?}");
}

#[test]
fn atan2_takes_two_values_of_one_unit() {
    let src = "component Aim {
    var heading = 0deg

    on use(by: Player) {
        let dx = 3m
        let dt = 4s
        heading = atan2(dx, dt)
    }
}
";
    let (d, _) = check(src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].1, "P0311", "{d:?}");
    assert!(d[0].2.contains("a distance and a time"), "{d:?}");
    // A bare `0` takes the other's unit; two plain numbers are plain.
    let (d, _) = check(&src.replace(
        "atan2(dx, dt)",
        "atan2(0, dx) + atan2(1, 2.5) + atan2(dt, 0)",
    ));
    assert!(d.is_empty(), "{d:?}");
    // `sqrt` of a quantity not squared is made plain first.
    let (d, _) = check(&src.replace("heading = atan2(dx, dt)", "let r = sqrt(dx)"));
    assert_eq!(d[0].1, "P0217", "{d:?}");
}
