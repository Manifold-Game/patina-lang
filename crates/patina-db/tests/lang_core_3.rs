//! lang-core-3: time and events, compiled. Each mod is built from strings through
//! every stage against Manifold's real host bundle and its linked module run on a
//! scripted host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// One `use` of `component` on entity 4, from entity 5, its part `local` starting
/// at `start`: the part after.
fn used(src: &str, component: &str, local: &str, start: Vec<u8>) -> Vec<u8> {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", src)]));
    let mut h = Scripted::new();
    h.parts.insert((4, part(local)), start);
    let mut run = Run::new(&linked, h);
    run.dispatch(component, "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part(local))].clone()
}

/// The first error building `src` alone: its code and words.
fn refused(src: &str) -> (&'static str, String) {
    let backend = backend().expect("an engine");
    first_error(&build(&backend, &[("mod.pta", src)]))
}

// ---- I1: rates over units other than seconds (dec:185-190) -------------------------

#[test]
fn a_rate_or_a_speed_over_any_time_unit_is_kept_a_second() {
    use patina_sema::Ty;
    use patina_sema::items::quantity;
    let near = |text: &str, want: f64, ty: Ty| {
        let (x, t) = quantity(text).unwrap_or_else(|| panic!("`{text}` is a quantity"));
        assert!((x - want).abs() < 1e-12, "`{text}` is {x}, not {want}");
        assert_eq!(t, ty, "`{text}`");
    };
    near("2/s", 2.0, Ty::Rate);
    near("30/min", 0.5, Ty::Rate);
    near("3_600/h", 1.0, Ty::Rate);
    near("1.5/ms", 1500.0, Ty::Rate);
    near("86400/d", 1.0, Ty::Rate);
    near("60m/min", 1.0, Ty::Speed);
    near("100cm/s", 1.0, Ty::Speed);
    near("18m/s", 18.0, Ty::Speed);
    assert_eq!(quantity("2/t"), None);
}

#[test]
fn a_rate_glues_to_a_number_only_where_no_call_follows() {
    use patina_syntax::SyntaxKind;
    use patina_syntax::lex::lex;
    let k: Vec<(SyntaxKind, String)> = lex("30/min 2/h 2/min(a, b) 4/s x/min")
        .into_iter()
        .filter(|t| !matches!(t.kind, SyntaxKind::Whitespace))
        .map(|t| (t.kind, t.text))
        .collect();
    assert_eq!(k[0], (SyntaxKind::Quantity, "30/min".into()));
    assert_eq!(k[1], (SyntaxKind::Quantity, "2/h".into()));
    // `2/min(a, b)` divides by a call.
    assert_eq!(k[2], (SyntaxKind::Int, "2".into()));
    assert_eq!(k[3].1, "/");
    assert_eq!(k[4].1, "min");
}

const RATES: &str = "component Rates {
    var out = 0.0

    on use(other) {
        let every: time = 1 / (30/min)
        out = every / 1s + (6/min) * 10s * 100
    }
}
";

#[test]
fn a_rate_a_minute_compiles_to_its_rate_a_second() {
    let Some(_) = backend() else { return };
    // One over 30 a minute is 2s; 6 a minute for 10s is 1.
    assert_eq!(
        used(RATES, "Rates", "rates", Bytes::default().float(0.0).done()),
        Bytes::default().float(102.0).done()
    );
}

#[test]
fn a_rate_a_tick_is_refused_with_words() {
    let Some(_) = backend() else { return };
    let (code, words) = refused(
        "component Ticks {
    var out = 0.0
    on use(other) { out = (2/t) * 1s }
}
",
    );
    assert_eq!(code, "P0902");
    assert!(words.contains("counted in ticks"), "{words}");
}

// ---- I6, I9: time of day, and a Moment in text (A8) --------------------------------

/// Real time is 2026-11-20 14:05 UTC, and the sun is at `fraction` of its day.
fn clocked(fraction: f32) -> Scripted {
    let mut h = Scripted::new();
    h.on("manifold:world/world-time#now-ms", |_, _| {
        Ok(vec![patina_interp::Val::I64(1_795_183_500_000)])
    });
    h.on("manifold:world/world-time#sun-of", move |cx, args| {
        let patina_interp::Val::I32(rp) = args[2] else {
            panic!("sun-of's return area: {args:?}")
        };
        let mut sun = vec![1u8, 0, 0, 0];
        sun.extend(fraction.to_le_bytes());
        sun.extend([0u8, 0, 0, 0]);
        sun.extend(1.0f32.to_le_bytes());
        cx.mem.write(rp as u32, &sun).unwrap();
        Ok(vec![])
    });
    h
}

const SHOWN: &str = "component Shown {
    var said = \"\"

    on use(other) {
        let at = now()
        var late = 0
        if world.clock.now > 20:00 { late = 1 }
        if world.clock.now >= 21:00 { late = 2 }
        said = \"{at} {at - 995d} {at - 25_000d} {at - 700_000d} {08:30} {world.clock.now} {late}\"
    }
}
";

fn shown_at(fraction: f32) -> String {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("mod.pta", SHOWN)]));
    let mut h = clocked(fraction);
    h.parts
        .insert((4, part("shown")), Bytes::default().text("").done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Shown", "use", (4, 40), (5, 50)).unwrap();
    let bytes = run.host().parts[&(4, part("shown"))].clone();
    // A string var: its length, then its bytes.
    String::from_utf8(bytes[1..].to_vec()).unwrap()
}

#[test]
fn a_moment_and_a_time_of_day_stand_in_text() {
    let Some(_) = backend() else { return };
    // 20:30 is 0.854166… of a day.
    assert_eq!(
        shown_at(20.5 / 24.0),
        "2026-11-20 14:05 UTC 2024-02-29 14:05 UTC 1958-06-10 14:05 UTC \
         0110-05-09 14:05 UTC 08:30 20:30 1"
    );
    // Midnight, and a fraction a hair under a whole day.
    assert_eq!(shown_at(0.0).rsplit(' ').nth(1), Some("00:00"));
    assert_eq!(shown_at(0.999_999_9).rsplit(' ').nth(1), Some("23:59"));
}

#[test]
fn a_time_of_day_is_written_from_00_00_to_23_59() {
    let Some(_) = backend() else { return };
    let (code, words) = refused(
        "component Late {
    var ok = false
    on use(other) { ok = world.clock.now > 24:00 }
}
",
    );
    assert_eq!(code, "P0302");
    assert!(words.contains("no time of day"), "{words}");
    // A time of day is no number.
    let (code, _) = refused(
        "component Sum {
    var ok = false
    on use(other) { ok = world.clock.now > 20 }
}
",
    );
    assert_ne!(code, "");
}

#[test]
fn a_moment_setting_is_declared_with_the_moment_role() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "mod.pta",
            "component Shop {
    let opens: Moment? = none
    var seen = 0
    on use(other) { seen += 1 }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let roles: Vec<(String, String)> = items(at(&decls, "script.field_roles"))
        .iter()
        .map(|r| {
            (
                text(at(r, "field")).to_string(),
                format!("{:?}", at(r, "role")),
            )
        })
        .collect();
    assert!(
        roles
            .iter()
            .any(|(f, r)| f == "opens" && r.contains("Moment")),
        "{roles:?}"
    );
}

#[test]
fn dawn_and_dusk_are_heard_as_the_world_s_events() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "mod.pta",
            "component Sky {
    var dawns = 0
    var dusks = 0
    on dawn { dawns += 1 }
    on dusk { dusks += 1 }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    let world = items(at(&decls, "script.handlers"))
        .iter()
        .find(|h| text(at(h, "system")) == "world_events")
        .map(|h| uint(at(h, "kinds")))
        .expect("the world's handler system");
    // `HostEvent::Dawn` is bit 3 and `Dusk` bit 4.
    assert_eq!(world & 0b11000, 0b11000, "{world:#b}");
}
