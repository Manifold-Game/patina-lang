//! Client code calls a function that only computes (the owner's rule, 2026-11-24):
//! a struct's function, or one added to a type with `extend`, that reads nothing
//! but its parameters and `self` and changes nothing is the same on every machine,
//! so one piece of logic answers the server's check and the player's preview.
//! Compiled through every stage against Manifold's real host bundle and run on a
//! scripted host (`patina_interp::scripted`). Fails without an engine.
//!
//! - an `extend` function and a struct's, called from `on frame` and from a client
//!   `on press`, give what the same calls give in server code;
//! - a function that only computes calls another that does;
//! - anything else is still P0854 at the call, and its help names the first thing
//!   the function does that is not computing: a component's var read, a host
//!   function that changes the world or reads it, a call of a function that does
//!   one of those, a needed component's function;
//! - a fault in a shared function, called from `on frame`, is that entity's
//!   problem in this machine's log, as a fault in the frame's own code is: the
//!   frame goes on, and the server's copy of the function still fails its run.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_sema::Assets;
use review_backend_support::*;

/// The test mod's one action: a button client code hears.
const ACTIONS: &str = r#"[
    (key: "game:zoom", kind: Button, scope: Local),
]"#;

fn input_assets() -> Assets {
    let mut a = assets();
    patina_manifold::assets::add_data_file(&mut a, "data/declarations/actions.ron", ACTIONS);
    a
}

/// What both sides run: is this spot on the road, and how a lane ranks it.
const SHARED: &str = "extend Vec3 {
    fn on_trace() -> bool {
        let m = 1.2m
        if self.x > -14m - m && self.x < 10m + m && self.z > -8m - m && self.z < -8m + m { return true }
        return false
    }
}

struct Lane {
    width: distance = 1.2m

    fn covers(spot: Vec3) -> bool => spot.x > -14m - width && spot.x < 10m + width

    fn rank(spot: Vec3) -> int {
        var n = 0
        if covers(spot) { n += 1 }
        if spot.on_trace() { n += 10 }
        return n
    }
}
";

const GAME: &str = "component Hook {
    sync var n = 0
}

component Wallet {
    var road = 0
    var rank = 0

    on use(other) {
        let spot = 4.0 * .east + 64.0 * .up + -8.0 * .south
        if spot.on_trace() { road += 1 }
        rank = Lane().rank(spot) + 100 * Lane(width: 6m).rank(12.0 * .east)
    }
}

client component Builder {
    needs hook: Hook
    var x = -20.0
    var on_road = 0
    var in_lane = 0
    var ranks = 0
    var pressed = 0

    on frame {
        let spot = x * .east + 64.0 * .up + -8.0 * .south
        x += 8.0
        if spot.on_trace() { on_road += 1 }
        if Lane().covers(spot) { in_lane += 1 }
        ranks += Lane(width: 6m).rank(spot)
    }

    on press(@game:zoom) {
        let spot = 4.0 * .east + -8.0 * .south
        if spot.on_trace() { pressed += 1 }
        pressed += 100 * Lane().rank(spot)
    }
}
";

/// `manifold:local_player`: the body 4, a lasting id, the connection 9.
fn local_player() -> Vec<u8> {
    let mut b = Vec::new();
    varint(4, &mut b);
    b.extend([7u8; 16]);
    varint(9, &mut b);
    b
}

/// `manifold:action_catalog_view`: the keys by view handle.
fn catalog(keys: &[&str]) -> Vec<u8> {
    let mut b = Vec::new();
    varint(keys.len() as u64, &mut b);
    for k in keys {
        varint(k.len() as u64, &mut b);
        b.extend(k.as_bytes());
    }
    b
}

/// `manifold:action_states_view`: the tick, the held, pressed and released bit
/// sets, no press counts and no values.
fn states(tick: u64, pressed: u8) -> Vec<u8> {
    let mut b = Vec::new();
    varint(tick, &mut b);
    for bits in [pressed, pressed, 0] {
        varint(1, &mut b);
        b.push(bits);
    }
    varint(0, &mut b);
    varint(0, &mut b);
    b
}

/// A client instance of `linked` on body 4, started: what its systems read
/// answered, the action states from `view`, and how many problems it reported.
fn client_run<'m>(
    backend: &patina_manifold::Backend,
    linked: &'m patina_manifold::Linked,
    view: &Rc<RefCell<Vec<u8>>>,
    bodies: &[u64],
) -> (Run<'m>, Rc<RefCell<usize>>) {
    let decls = declared(backend, linked);
    let res = &backend.bundle.description.resources;
    let (me_id, catalog_id, states_id) = (
        res["local_player"].type_id,
        res["action_catalog"].type_id,
        res["action_states"].type_id,
    );
    let mut h = Scripted::new();
    for e in bodies {
        fresh(&mut h, &decls, *e, true);
    }
    let now = Rc::clone(view);
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.read-resource",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let id = args[1].i64() as u64;
            let bytes = match id {
                _ if id == me_id => local_player(),
                _ if id == catalog_id => catalog(&["game:zoom"]),
                _ if id == states_id => now.borrow().clone(),
                other => panic!("read resource {other}"),
            };
            cx.list_at(rp, 1, 4, &bytes);
            Ok(vec![])
        },
    );
    let carriers = bodies.to_vec();
    h.on(
        "manifold:ecs/resource-bundle#[method]resource-bundle-handle.query-entities",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let bytes: Vec<u8> = carriers.iter().flat_map(|e| e.to_le_bytes()).collect();
            let p = cx.alloc(&bytes);
            cx.u32(rp, p);
            cx.u32(rp + 4, carriers.len() as u32);
            Ok(vec![])
        },
    );
    h.on("manifold:render/world-overlay#draw-frame", ok);
    let logged: Rc<RefCell<usize>> = Rc::default();
    let n = Rc::clone(&logged);
    h.on("manifold:core/diagnostics#report", move |_, _| {
        *n.borrow_mut() += 1;
        Ok(vec![])
    });
    let mut run = Run::new(linked, h);
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + 16);
    run.m.mem.write(AT, &[1, 1]).unwrap();
    run.call("patina.export.start", &[Val::I32(AT as i32), Val::I32(2)])
        .unwrap();
    (run, logged)
}

/// The client's systems, by name, in the order `run-system` numbers them.
fn client_systems(
    backend: &patina_manifold::Backend,
    linked: &patina_manifold::Linked,
) -> Vec<String> {
    let decls = declared(backend, linked);
    items(at(&decls, "client"))
        .iter()
        .flat_map(|m| items(at(m, "systems")).iter())
        .map(|s| text(at(s, "name")).to_string())
        .collect()
}

fn system(run: &mut Run<'_>, index: i32) {
    run.call("patina.export.run_system", &[Val::I32(index), Val::I32(1)])
        .unwrap();
}

#[test]
fn client_code_calls_what_only_computes_and_gets_what_the_server_gets() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(
        &backend,
        &[("shared.pta", SHARED), ("game.pta", GAME)],
        input_assets(),
    ));
    assert_eq!(
        client_systems(&backend, &linked),
        ["patina_input", "patina_frame"]
    );
    // A function that can't fault is the one function, called by both sides. One
    // that can (`rank` adds ints) has a copy for client code, whose fault ends a
    // frame's run where the server's fails its own.
    let copies: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .filter(|name| name.ends_with("@client"))
        .collect();
    assert_eq!(copies, ["Lane.rank@client"]);

    // The server's answers: the spot is on the road, the lane's rank of it 11, and
    // a wide lane's rank of a spot off the road 1.
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("wallet")), Bytes::default().int(0).int(0).done());
    let mut server = Run::new(&linked, h);
    server.dispatch("Wallet", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(
        server.host().parts[&(4, part("wallet"))],
        Bytes::default().int(1).int(111).done()
    );

    // The player's machine: six frames walk `x` from -20 to 20 in eights. The road
    // and the lane's reach take -12, -4 and 4; the wide lane's rank is 1 for each
    // of -12, -4, 4 and 12, and 10 more for each on the road.
    let view: Rc<RefCell<Vec<u8>>> = Rc::new(RefCell::new(states(1, 0)));
    let (mut run, logged) = client_run(&backend, &linked, &view, &[4]);
    for _ in 0..6 {
        system(&mut run, 1);
    }
    let builder = |x: f64, on_road: i64, in_lane: i64, ranks: i64, pressed: i64| {
        Bytes::default()
            .float(x)
            .int(on_road)
            .int(in_lane)
            .int(ranks)
            .int(pressed)
            .done()
    };
    assert_eq!(
        run.host().parts[&(4, part("builder--client"))],
        builder(28.0, 3, 3, 34, 0)
    );
    // A press: the same spot the server asked about, and the same answers.
    *view.borrow_mut() = states(2, 0b1);
    system(&mut run, 0);
    assert_eq!(
        run.host().parts[&(4, part("builder--client"))],
        builder(28.0, 3, 3, 34, 1101)
    );
    assert_eq!(*logged.borrow(), 0, "no problem reported");
}

// ---- What is still refused, and why -------------------------------------------------

/// Every error of a mod of one script, as (code, token, message, help).
fn errors(text: &str) -> Vec<(String, String, String, String)> {
    let backend = backend().expect("an engine");
    let b = build_with(&backend, &[("probe.pta", text)], input_assets());
    b.diagnostics
        .iter()
        .filter(|x| x.is_error())
        .map(|x| {
            (
                x.code.to_string(),
                text[x.range.start as usize..x.range.end as usize].to_string(),
                x.message.clone(),
                x.help.clone().unwrap_or_default(),
            )
        })
        .collect()
}

/// A mod whose client frame makes `call`, beside `items`.
fn probe(items: &str, call: &str) -> String {
    format!(
        "component Hook {{
    sync var n = 0
    var secret = 1
    pub fn cost() -> int => secret * 2
    pub fn two() -> int => 2
}}

{items}

client component Look {{
    needs hook: Hook
    var seen = 0

    on frame {{
        seen = {call}
    }}
}}
"
    )
}

#[test]
fn what_does_more_than_compute_is_refused_with_its_reason() {
    for (items, call, reason) in [
        // It reads a component's var, through an entity it was handed.
        (
            "struct Shop {
    fn worth(of: Entity with Hook) -> int => of.Hook.secret
}",
            "Shop().worth(entity)",
            "`Shop.worth` reads `Hook.secret`, a component's var.",
        ),
        // It calls a host function that changes the world.
        (
            "extend Vec3 {
    fn ring(at: Entity) -> int {
        at.make_noise(loudness: 3)
        return 1
    }
}",
            "(1.0 * .up).ring(entity)",
            "`Vec3.ring` calls `Entity.make_noise`, which changes the world.",
        ),
        // It reads the world.
        (
            "struct Sky {
    fn dark() -> int {
        if world.clock.is_night { return 1 }
        return 0
    }
}",
            "Sky().dark()",
            "`Sky.dark` reads `Clock.is_night`, which is the world's to say.",
        ),
        // It calls a function that does not only compute: the first thing that one
        // does is named, through the call.
        (
            "extend Vec3 {
    fn ring(at: Entity) -> int {
        at.make_noise(loudness: 3)
        return 1
    }
    fn twice(at: Entity) -> int => 2 * self.ring(at)
}",
            "(1.0 * .up).twice(entity)",
            "`Vec3.twice` calls `Vec3.ring`, which calls `Entity.make_noise`, which changes the world.",
        ),
        // A needed component's function, whatever it does: one that reads its
        // component's var, and one that reads nothing.
        (
            "",
            "hook.cost()",
            "`Hook.cost` reads `secret`, a component's var. It is a component's function, and runs on the server with its component",
        ),
        (
            "",
            "hook.two()",
            "`Hook.two` is a component's function, and runs on the server with its component",
        ),
    ] {
        let got = errors(&probe(items, call));
        let first = got.first().unwrap_or_else(|| panic!("{call}: no error"));
        assert_eq!(
            (first.0.as_str(), first.1.as_str(), first.2.as_str()),
            (
                "P0854",
                call,
                "Client code can only change how things look."
            ),
            "{call}: {got:#?}"
        );
        assert!(first.3.starts_with(reason), "{call}: {}", first.3);
        assert_eq!(got.len(), 1, "{call}: {got:#?}");
    }
}

/// The case the rule was decided on: one test of a spot, asked by the server's
/// request handler and by the pointer's preview.
#[test]
fn the_server_s_check_and_the_player_s_preview_share_one_function() {
    let got = errors(
        "extend Vec3 {
    fn on_trace() -> bool {
        let m = 1.2m
        if self.x > -14m - m && self.x < 10m + m && self.z > -8m - m && self.z < -8m + m { return true }
        return false
    }
}

struct Lane {
    width: distance = 1.2m
    fn covers(spot: Vec3) -> bool => spot.x > -14m - width && spot.x < 10m + width
}

component Wallet {
    sync var placed = 0

    on request place(player: Player, x: float, z: float) {
        let spot = x * .east + 64.0 * .up + z * .south
        if spot.on_trace() { return }
        placed += 1
    }
}

client component Builder {
    needs wallet: Wallet

    on frame {
        if let spot = pointer.on_ground(at: 64m) {
            if spot.on_trace() || !Lane().covers(spot) {
                draw.ring(at: spot, normal: .up, radius: 0.5m, colour: .red)
            } else {
                draw.ring(at: spot, normal: .up, radius: 0.5m, colour: .green)
            }
        }
    }
}
",
    );
    assert!(got.is_empty(), "{got:#?}");
}

/// Functions that call each other only compute when neither does anything else,
/// and a client component's own function calls a shared one as its handlers do.
#[test]
fn a_circle_of_calls_only_computes() {
    let got = errors(&probe(
        "struct Steps {
    fn even(n: int) -> bool {
        if n == 0 { return true }
        return odd(n - 1)
    }
    fn odd(n: int) -> bool {
        if n == 0 { return false }
        return even(n - 1)
    }
}

client component Count {
    var evens = 0
    fn tally(n: int) {
        if Steps().even(n) { evens += 1 }
    }
    on frame {
        tally(evens)
    }
}",
        "0",
    ));
    assert!(got.is_empty(), "{got:#?}");
}

/// Another client component's function is not shared code either: it runs with
/// that component's own vars.
#[test]
fn another_client_component_s_function_is_refused() {
    let got = errors(
        "client component Glow {
    var level = 0
    pub fn pulse() -> int => level
}

client component Look {
    needs glow: Glow
    var seen = 0

    on frame {
        seen = glow.pulse()
    }
}
",
    );
    assert_eq!(got.len(), 1, "{got:#?}");
    assert_eq!(
        (got[0].0.as_str(), got[0].1.as_str()),
        ("P0854", "glow.pulse()")
    );
    assert!(
        got[0]
            .3
            .starts_with("`Glow.pulse` is another client component's function"),
        "{}",
        got[0].3
    );
}

/// Server code calls every one of them as before: the rule is client code's.
#[test]
fn the_same_functions_are_server_code_s_to_call() {
    let got = errors(
        "component Hook {
    var secret = 1
}

struct Shop {
    fn worth(of: Entity with Hook) -> int => of.Hook.secret
}

extend Vec3 {
    fn ring(at: Entity) -> int {
        at.make_noise(loudness: 3)
        return 1
    }
}

component Till {
    needs hook: Hook
    var seen = 0
    on use(other) {
        seen = Shop().worth(entity) + (1.0 * .up).ring(other)
    }
}
",
    );
    assert!(got.is_empty(), "{got:#?}");
}

// ---- A fault in a shared function -----------------------------------------------------

const FAULTY: &str = "struct Share {
    fn of(parts: int) -> int => 12 % parts
}

component Hook {
    sync var d = 0
}

component Till {
    var got = 0
    on use(other) {
        got = Share().of(got)
    }
}

client component Look {
    needs hook: Hook
    var got = 0

    on frame {
        got = 100 + Share().of(hook.d)
        got += 1000
    }
}
";

/// Two bodies: one's frame calls the shared function with what faults it (`%` by
/// zero), the other's with what doesn't. The fault is the first body's problem in
/// this machine's log, and ends that body's frame only; the server's run of the
/// same function fails as any server fault does.
#[test]
fn a_fault_in_a_shared_function_is_the_frame_s_own() {
    let backend = backend().expect("an engine");
    let linked = linked(build_with(
        &backend,
        &[("share.pta", FAULTY)],
        input_assets(),
    ));
    assert_eq!(client_systems(&backend, &linked), ["patina_frame"]);
    // The function can fault, so client code has a copy of its own, whose fault
    // returns; the server's still traps.
    assert!(linked.pir.function("Share.of@client").is_some());
    assert!(linked.pir.function("Share.of").is_some());
    let view: Rc<RefCell<Vec<u8>>> = Rc::new(RefCell::new(states(1, 0)));
    let (mut run, logged) = client_run(&backend, &linked, &view, &[4, 5]);
    for (e, d) in [(4u64, 0i64), (5, 5)] {
        run.host()
            .parts
            .insert((e, part("hook--public")), Bytes::default().int(d).done());
    }
    system(&mut run, 0);
    assert_eq!(*logged.borrow(), 1, "the first body's fault, reported");
    assert_eq!(
        run.host().parts[&(4, part("look--client"))],
        Bytes::default().int(0).done(),
        "the body whose frame faulted keeps its vars"
    );
    assert_eq!(
        run.host().parts[&(5, part("look--client"))],
        Bytes::default().int(1102).done(),
        "the other body's frame ran whole"
    );

    // The server's copy still fails its run: a trap, after the host is told.
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("till")), Bytes::default().int(0).done());
    let mut server = Run::new(&linked, h);
    assert!(
        server.dispatch("Till", "use", (4, 40), (5, 50)).is_err(),
        "a fault in server code fails the run"
    );
}
