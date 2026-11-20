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

// ---- I2, I3: `on tick`, and a timer's code that waits (T5) --------------------------

use patina_host::Value;
use patina_interp::Val;

/// One due timer's row, as the engine packs it.
fn row(entity: (u64, u64), component: u64, timer: u32, starting: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&entity.0.to_le_bytes());
    out.extend_from_slice(&entity.1.to_le_bytes());
    out.extend_from_slice(&component.to_le_bytes());
    out.extend_from_slice(&timer.to_le_bytes());
    out.extend_from_slice(&u32::from(starting).to_le_bytes());
    out
}

/// A host at 20 ticks a second with `entity` fresh, that hands `due` at every
/// `take-due`, takes every `ran`, and starts tasks numbered from 5.
fn timer_host(decls: &Value, entity: u64, due: Vec<u8>) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    h.tick_rate = 20;
    fresh(&mut h, decls, entity, false);
    h.on("manifold:core/timers#take-due", move |cx, args| {
        let rp = args[1].i32() as u32;
        let at = cx.alloc(&due);
        cx.u32(rp, at);
        cx.u32(rp + 4, due.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/timers#ran", |_, _| Ok(vec![Val::I32(0)]));
    let mut next = 5u64;
    h.on("manifold:core/tasks#start", move |cx, args| {
        let rp = args[2].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, next);
        next += 1;
        Ok(vec![])
    });
    h
}

fn timer_ids(decls: &Value) -> Vec<(u32, String)> {
    items(at(decls, "script.entity_timers"))
        .iter()
        .map(|t| (uint(at(t, "id")) as u32, text(at(t, "name")).to_string()))
        .collect()
}

const A: (u64, u64) = (7, 700);

const TICKER: &str = "component Ticker {
    sync var ticks = 0
    on tick { ticks += 1 }
}
";

#[test]
fn on_tick_is_a_timer_of_one_tick() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("t.pta", TICKER)]));
    let decls = declared(&backend, &linked);
    let timers = timer_ids(&decls);
    assert_eq!(timers.len(), 1);
    assert_eq!(timers[0].1, "Ticker.tick");
    let h = timer_host(&decls, A.0, row(A, part("ticker"), timers[0].0, false));
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.timers", &[Val::I32(1)]).unwrap();
    assert_eq!(
        run.host()
            .written(A.0, part("ticker--public"))
            .last()
            .map(|w| w.bytes.clone()),
        Some(Bytes::default().int(1).done())
    );
    let ran = run.host().asked("manifold:core/timers#ran");
    assert_eq!(ran[0].args[3].i32(), 1, "answered one tick");
}

const PACER: &str = "component Pacer {
    sync var laps = 0
    on every 1s {
        laps += 1
        wait 2.5s
        laps += 10
    }
}
";

#[test]
fn a_timer_whose_code_waits_starts_it_and_skips_while_it_runs() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("p.pta", PACER)]));
    let decls = declared(&backend, &linked);
    let timers = timer_ids(&decls);
    let h = timer_host(&decls, A.0, row(A, part("pacer"), timers[0].0, false));
    let mut run = Run::new(&linked, h);
    // The first run starts the timer's code as a task; its lines are the task's.
    run.call("patina.sys.timers", &[Val::I32(1)]).unwrap();
    assert_eq!(run.host().asked("manifold:core/tasks#start").len(), 1);
    assert!(
        run.host().written(A.0, part("pacer--public")).is_empty(),
        "the code runs in the task, not in the timer's run"
    );
    // While the task is kept, the next runs skip: nothing more is started.
    run.call("patina.sys.timers", &[Val::I32(1)]).unwrap();
    run.call("patina.sys.timers", &[Val::I32(1)]).unwrap();
    assert_eq!(run.host().asked("manifold:core/tasks#start").len(), 1);
    // Each run is still answered its interval.
    let ran = run.host().asked("manifold:core/timers#ran");
    assert_eq!(ran.len(), 3);
    assert!(ran.iter().all(|a| a.args[3].i32() == 20), "one second");
    // The task's function waits; the timer's run does not.
    let sites: Vec<String> = items(at(&decls, "tasks.sites"))
        .iter()
        .map(|s| text(at(s, "name")).to_string())
        .collect();
    assert!(
        sites.iter().all(|s| s.starts_with("Pacer.every 1s#body")),
        "{sites:?}"
    );
}

// ---- I8: `on settings_changed` (dec:71-76) -----------------------------------------

#[test]
fn settings_changed_is_heard_as_the_entity_s_event() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "mod.pta",
            "component Lamp {
    let brightness = 0.5
    var last = 0
    on settings_changed(why: SettingsChange) {
        match why {
            .edited => why_seen(1)
            .reset => why_seen(2)
            .new_default => why_seen(3)
            .cleared => why_seen(4)
        }
    }
    fn why_seen(n: int) { last = n }
}
",
        )],
    ));
    let decls = declared(&backend, &linked);
    // `EntityEvent::SettingsChanged` is the entity channel's bit 28, above the
    // host kinds' 32.
    let kinds: Vec<u64> = items(at(&decls, "script.handlers"))
        .iter()
        .map(|h| uint(at(h, "kinds")))
        .collect();
    assert!(
        kinds.iter().any(|k| k & (1 << (32 + 28)) != 0),
        "{kinds:x?}"
    );
}

#[test]
fn a_component_with_no_settings_hears_no_settings_change() {
    let Some(_) = backend() else { return };
    let (code, words) = refused(
        "component Bare {
    var n = 0
    on settings_changed { n += 1 }
}
",
    );
    assert_eq!(code, "P0501");
    assert!(words.contains("has no settings"), "{words}");
}

// ---- I7: `sync` events (C9) --------------------------------------------------------

const HERO: &str = "component Hero {
    sync var level = 1
    sync(owner) event leveled_up(level: int)
    event quietly(level: int)
    on use(other) {
        level += 1
        emit leveled_up(level)
        emit quietly(level)
    }
}

client component HeroLook {
    needs hero: Hero
    var flashes = 0
    on hero.leveled_up(level: int) { flashes += level }
}
";

#[test]
fn a_sync_event_is_declared_and_sent_to_players_machines_too() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hero.pta", HERO)]));
    let decls = declared(&backend, &linked);
    let synced: Vec<(String, u64)> = items(at(&decls, "script.synced_events"))
        .iter()
        .map(|e| (text(at(e, "key")).to_string(), uint(at(e, "audience"))))
        .collect();
    assert_eq!(synced, [("hero.leveled_up".to_string(), 1)]);
    // Players' machines run its client handler, in a system of their own that
    // takes host events' synced-event kind (bit 22).
    let kinds: Vec<(String, u64)> = items(at(&decls, "script.handlers"))
        .iter()
        .map(|h| (text(at(h, "system")).to_string(), uint(at(h, "kinds"))))
        .collect();
    assert!(
        kinds
            .iter()
            .any(|(s, k)| s == "patina_synced" && *k == 1 << 22),
        "{kinds:?}"
    );
    // The raise is the server's as before, and the sync event is sent too, by the
    // entity's lasting id, with the same values.
    let mut h = Scripted::new();
    h.server = true;
    fresh(&mut h, &decls, 4, false);
    let ok = |cx: &mut patina_interp::scripted::Cx<'_>, args: &[Val]| {
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    };
    h.on("manifold:entity/messages#raise", ok);
    let keys = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = keys.clone();
    h.on("manifold:entity/messages#emit", move |cx, args| {
        seen.borrow_mut().push(cx.text(args[1], args[2]));
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Hero", "use", (4, 40), (5, 50)).unwrap();
    let raised = run.host().asked("manifold:entity/messages#raise");
    assert_eq!(raised.len(), 2, "both events are raised");
    let sent = run.host().asked("manifold:entity/messages#emit").to_vec();
    assert_eq!(sent.len(), 1, "only the sync event is sent");
    assert_eq!(sent[0].args[0], Val::I64(40), "the lasting id");
    assert_eq!(*keys.borrow(), ["hero.leveled_up".to_string()]);
}

#[test]
fn client_code_hears_only_sync_events() {
    let Some(_) = backend() else { return };
    let (code, words) = refused(
        "component Hero {
    event quietly(level: int)
    on use(other) { emit quietly(1) }
}
client component HeroLook {
    needs hero: Hero
    var n = 0
    on hero.quietly(level: int) { n += level }
}
",
    );
    assert_eq!(code, "P0853");
    assert!(words.contains("stays on the server"), "{words}");
    // A sync event carries values players' machines can read.
    let (code, words) = refused(
        "component Hero {
    sync event struck(by: Entity)
    on use(other) { emit struck(other) }
}
",
    );
    assert_eq!(code, "P0406");
    assert!(words.contains("players' machines can read"), "{words}");
}

#[test]
fn a_timer_that_waits_only_through_a_call_is_a_task_too() {
    let Some(backend) = backend() else { return };
    let src = "component Pacer {
    sync var laps = 0
    fn slowly() {
        wait 1s
        laps += 1
    }
    on every 1s {
        slowly()
    }
}
";
    let linked = linked(build(&backend, &[("p.pta", src)]));
    let decls = declared(&backend, &linked);
    let sites: Vec<String> = items(at(&decls, "tasks.sites"))
        .iter()
        .map(|s| text(at(s, "name")).to_string())
        .collect();
    assert!(
        sites.iter().any(|s| s == "Pacer.every 1s#body"),
        "the timer's code waits where it calls `slowly`: {sites:?}"
    );
}

#[test]
fn on_tick_takes_nothing() {
    let Some(_) = backend() else { return };
    let (code, _) = refused(
        "component T {
    var n = 0
    on tick(dt) { n += 1 }
}
",
    );
    assert_eq!(code, "P0506");
}
