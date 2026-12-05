//! Mods working together (proofs-d): the refusals and the glue the decisions under
//! "Mods working together" name, each built from strings against Manifold's real host
//! bundle. Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::{Build, Db};
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Backend;
use review_backend_support::*;

/// The provider `id` built from `text`, without an error, and its surface.
fn provider(backend: &Arc<Backend>, id: &str, text: &str) -> patina_sema::Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file(&format!("scripts/{id}.pta"), text.to_string());
    let b = db.build(id, &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{id} builds: {errors:#?}");
    db.interface(id)
}

/// The mod `game` of `text`, built against `surfaces`, `optional` among them.
fn dependent(
    backend: &Arc<Backend>,
    text: &str,
    surfaces: Vec<patina_sema::Interface>,
    optional: &[&str],
) -> Build {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/game.pta", text.to_string());
    db.set_interfaces(surfaces);
    db.set_optional_deps(optional.iter().map(|s| s.to_string()).collect());
    db.build("game", &Default::default())
}

/// The errors, as `(code, message)`, in order.
fn errors(b: &Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

fn codes(b: &Build) -> Vec<&'static str> {
    errors(b).into_iter().map(|(c, _)| c).collect()
}

const PUMPS: &str = "pub component Pump {
    pub var rate = 1

    pub fn set_rate(r: int) {
        rate = r
    }
}
";

/// A trait is a promise of functions and events: it holds no state, so a `var` in
/// one is refused [traits decisions; H1].
#[test]
fn a_trait_holds_no_state() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "task.pta",
            "trait Chore {\n    var done: int\n    fn goal() -> int\n}\n",
        )],
    );
    let e = errors(&b);
    assert_eq!(e[0].0, "P0101", "{e:#?}");
    assert!(e[0].1.contains("found `var`"), "{e:#?}");
}

/// A block type's function that offers a trait's function the trait doesn't mark
/// `acts` computes only, as a component's does: a change in it is P0491 [H3, C16].
#[test]
fn a_block_offerers_quiet_function_computes_only() {
    let Some(backend) = backend() else { return };
    let trait_src = "pub trait Freezable {\n    fn freeze(duration: time) acts\n    fn is_frozen() -> bool => false\n}\n";
    let belt = |is_frozen: &str| {
        format!(
            "block Belt: Freezable {{\n    fn freeze(duration: time) acts {{\n        block.frozen = true\n    }}\n\n    fn is_frozen() -> bool {{\n{is_frozen}\n    }}\n}}\n"
        )
    };
    let built = |src: &str| {
        let mut a = assets();
        a.add_block(
            patina_manifold::block_defs::read(
                "belt.ron",
                "Block(\n    name: \"m:belt\",\n    properties: [(name: \"frozen\", kind: Bool, default: false)],\n)",
            )
            .expect("a definition"),
        );
        build_with(
            &backend,
            &[("freezable.pta", trait_src), ("belt.pta", src)],
            a,
        )
    };
    // It reads: it computes only, and builds.
    let b = built(&belt("        return block.frozen"));
    assert_eq!(errors(&b), [], "reading is working out");
    // It writes a property: a change, refused where it is written.
    let b = built(&belt("        block.frozen = false\n        return false"));
    let e = errors(&b);
    assert_eq!(codes(&b), ["P0491"], "{e:#?}");
    assert!(
        e[0].1.starts_with("`is_frozen` only works things out"),
        "{e:#?}"
    );
}

/// Only the server is told whether an optional dependency loaded, so in predicted
/// code an `if mod` goes in `server { }` (P0835); there, and in a server handler, it
/// builds [E2; P0835].
#[test]
fn if_mod_in_predicted_code_goes_in_server() {
    let Some(backend) = backend() else { return };
    let pumps = || vec![provider(&backend, "pumps", PUMPS)];
    let hook = |body: &str| {
        format!(
            "component Hook {{\n    sync var n = 0\n    var m = 0\n\n    predicted on press(@game:grapple) {{\n        n += 1\n{body}\n    }}\n}}\n"
        )
    };
    let b = dependent(
        &backend,
        &hook("        if mod pumps {\n            n += 1\n        }"),
        pumps(),
        &["pumps"],
    );
    let e = errors(&b);
    assert_eq!(codes(&b), ["P0835"], "{e:#?}");
    assert!(e[0].1.contains("`if mod`"), "{e:#?}");
    let fix = b
        .diagnostics
        .iter()
        .find(|d| d.code == "P0835")
        .unwrap()
        .fixes
        .first()
        .expect("a fix that wraps it");
    assert!(fix.title.contains("server"), "{}", fix.title);
    // Inside `server { }`: the player's machine skips it.
    let b = dependent(
        &backend,
        &hook(
            "        server {\n            if mod pumps {\n                m += 1\n            }\n        }",
        ),
        pumps(),
        &["pumps"],
    );
    assert_eq!(errors(&b), []);
    assert!(b.linked.is_some());
    // A server handler asks it as it likes.
    let b = dependent(
        &backend,
        "component Hook {\n    var n = 0\n\n    on use(by: Player) {\n        if mod pumps {\n            n += 1\n        }\n    }\n}\n",
        pumps(),
        &["pumps"],
    );
    assert_eq!(errors(&b), []);
}

/// Client code can't hear a trait's event: the engine raises it on the server
/// (P0853) [X4(b)].
#[test]
fn client_code_is_refused_a_traits_event() {
    let Some(backend) = backend() else { return };
    let hot = "pub trait Hot {\n    fn heat() -> int\n    event flared()\n}\n";
    let b = build(
        &backend,
        &[
            ("hot.pta", hot),
            (
                "glow.pta",
                "client component Glow {\n    var seen = 0\n\n    on Hot.flared(thing: Hot) {\n        seen += 1\n    }\n}\n",
            ),
        ],
    );
    assert_eq!(codes(&b), ["P0853"], "{:#?}", errors(&b));
    // The server's component hears it.
    let b = build(
        &backend,
        &[
            ("hot.pta", hot),
            (
                "glow.pta",
                "component Glow {\n    var seen = 0\n\n    on Hot.flared(thing: Hot) {\n        seen += 1\n    }\n}\n",
            ),
        ],
    );
    assert_eq!(errors(&b), []);
}

/// A block can't `needs` a dependency's component: a block needs only its own mod's
/// (P0223).
#[test]
fn a_block_is_refused_a_dependencys_component() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        "block Bloom {\n    needs pump: Pump\n}\n",
        vec![provider(&backend, "pumps", PUMPS)],
        &[],
    );
    let e = errors(&b);
    assert!(
        e.iter()
            .any(|(c, m)| *c == "P0223" && m.contains("a block needs only its own mod's")),
        "{e:#?}"
    );
}

/// What a function fails with must cross between mods, or the function isn't
/// callable from another mod, and the compiler says why where another mod calls it
/// (P0215).
#[test]
fn a_failure_that_cant_cross_is_said_where_the_function_is() {
    let Some(backend) = backend() else { return };
    let till = provider(
        &backend,
        "oops",
        "pub enum Oops {\n    said(why: text)\n}\n\npub component Till {\n    pub var held = 0\n\n    pub fn take(n: int) fails Oops {\n        held -= n\n    }\n}\n",
    );
    let b = dependent(
        &backend,
        "component Clerk {\n    needs till: Till\n\n    on use(by: Player) {\n        till.take(2) ?? return\n    }\n}\n",
        vec![till],
        &[],
    );
    let e = errors(&b);
    assert!(
        e.iter().any(
            |(c, m)| *c == "P0215" && m.contains("what it fails with can't cross between mods")
        ),
        "{e:#?}"
    );
}

/// A dependency's `extend` function never waits: the dependency's own build refuses
/// one that does (P0815), so none reaches a surface for a dependent to call.
#[test]
fn a_dependencys_extend_function_that_waits_is_refused() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/motions.pta",
        "extend Motions {\n    pub fn later() {\n        wait 1s\n    }\n}\n".to_string(),
    );
    let b = db.build("motions", &Default::default());
    assert!(codes(&b).contains(&"P0815"), "{:#?}", errors(&b));
}

/// Predicted code calls a dependency's function only where the dependency's surface
/// marks it predictable (`// predicted`); anything else is P0836, whether through
/// `needs` or an `extend` [K3].
#[test]
fn a_dependencys_function_its_surface_doesnt_mark_predictable_is_p0836() {
    let Some(backend) = backend() else { return };
    // Through `needs`: `set_rate` is no predictable function.
    let b = dependent(
        &backend,
        "component Hook {\n    sync var n = 0\n    needs pump: Pump\n\n    predicted on press(@game:grapple) {\n        n += 1\n        pump.set_rate(2)\n    }\n}\n",
        vec![provider(&backend, "pumps", PUMPS)],
        &[],
    );
    assert!(codes(&b).contains(&"P0836"), "{:#?}", errors(&b));
    // An `extend` on the presser's body whose surface line has no mark.
    let unmarked = patina_sema::Interface {
        module: "motions".into(),
        text: "extend Motions {\n    pub fn noisy()\n}\n".into(),
        namespace: None,
    };
    let hook = |surface: patina_sema::Interface, call: &str| {
        dependent(
            &backend,
            &format!(
                "component Hook {{\n    sync var n = 0\n\n    predicted on press(@game:grapple) {{\n        n += 1\n{call}\n    }}\n}}\n"
            ),
            vec![surface],
            &[],
        )
    };
    let b = hook(unmarked.clone(), "        entity.motion.noisy()");
    let e = errors(&b);
    assert_eq!(codes(&b), ["P0836"], "{e:#?}");
    assert!(e[0].1.contains("noisy"), "{e:#?}");
    // In `server { }` it builds.
    let b = hook(
        unmarked,
        "        server {\n            entity.motion.noisy()\n        }",
    );
    assert_eq!(errors(&b), []);
    // Marked predictable, it is called where it stands.
    let marked = patina_sema::Interface {
        module: "motions".into(),
        text: "extend Motions {\n    pub fn noisy() // predicted\n}\n".into(),
        namespace: None,
    };
    let b = hook(marked, "        entity.motion.noisy()");
    assert_eq!(errors(&b), []);
}

const BOARD: &str = "pub struct Mark {
    who: Player
    n: int
}

pub component Board {
    pub var marks = 0

    pub fn mark(m: Mark) {
        marks += m.n
    }
}
";

const CLERK: &str = "component Clerk {
    needs board: Board

    on use(by: Player) {
        board.mark(Mark(who: by, n: 2))
    }
}
";

/// A struct holding a player crosses between mods as an event carries it: the
/// dependent builds it and calls the dependency's function with it.
#[test]
fn a_struct_holding_a_player_crosses_between_mods() {
    let Some(backend) = backend() else { return };
    let b = dependent(
        &backend,
        CLERK,
        vec![provider(&backend, "board", BOARD)],
        &[],
    );
    let linked = linked(b);
    let f = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name.starts_with("Clerk.use"))
        .expect("the handler");
    let pir = patina_ir::print::function(f);
    assert!(pir.contains("patina.remote.board::Board.mark"), "{pir}");
}

/// The guard around a call into a dependency says whether the caller's frames go to
/// the host: in a mod none of whose components offers a trait nothing can come back,
/// so it says no whatever it is called on; once one offers a trait, it says yes
/// [X3; `772c7ff`].
#[test]
fn the_guard_leaves_the_frames_alone_in_a_mod_that_offers_no_trait() {
    let Some(backend) = backend() else { return };
    let guard = "patina.guard.remote.board::Board.mark";
    let asked = |text: &str| {
        let b = dependent(
            &backend,
            text,
            vec![provider(&backend, "board", BOARD)],
            &[],
        );
        let linked = linked(b);
        assert!(
            linked.pir.functions.iter().any(|f| f.name == guard),
            "the call's guard"
        );
        let mut run = Run::new(&linked, Scripted::new());
        [(4, 4), (4, 5)].map(|(own, target)| {
            run.call(guard, &[Val::I64(own), Val::I64(target)]).unwrap()[0].i32()
        })
    };
    assert_eq!(asked(CLERK), [0, 0], "nothing offers a trait: no frames");
    let offering = format!(
        "{CLERK}\ntrait Shiny {{\n    fn gleam() -> int\n}}\n\ncomponent Glint: Shiny {{\n    fn gleam() -> int => 1\n}}\n"
    );
    assert_eq!(
        asked(&offering),
        [1, 1],
        "a trait could bring the call back"
    );
}

/// A `pub var`'s getter skips the entity's lasting id and the needs check unless the
/// var holds a value kept by that id: `rate`'s getter asks no `ref-of` and checks no
/// `needs`, where a `pub fn` reading it checks both; an amount's getter asks the id
/// [`772c7ff`, `840d25f`, `94cbc9b`].
#[test]
fn a_pub_vars_getter_asks_the_lasting_id_only_for_a_value_kept_by_it() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/purse.pta",
        "pub amount Coins

component Wallet {
    var n = 0
}

pub component Purse {
    needs wallet: Wallet
    pub var rate = 1
    pub var held: Coins = Coins.zero

    pub fn peek() -> int {
        return rate
    }
}
"
        .to_string(),
    );
    let b = db.build("purse", &Default::default());
    let linked = linked(b);
    let offer = |name: &str| {
        let f = linked
            .pir
            .functions
            .iter()
            .find(|f| f.name == format!("patina.offer.Purse.{name}"))
            .unwrap_or_else(|| panic!("{name}'s offer"));
        patina_ir::print::function(f)
    };
    let fail_here = patina_manifold::glue_ext::FAIL_HERE;
    let peek = offer("peek");
    assert!(peek.contains("ref-of"), "a function asks the id: {peek}");
    assert!(
        peek.contains(fail_here),
        "and checks what Purse needs: {peek}"
    );
    let rate = offer("rate#get");
    assert!(
        !rate.contains("ref-of"),
        "a plain value: no lasting id: {rate}"
    );
    assert!(!rate.contains(fail_here), "and no needs check: {rate}");
    let held = offer("held#get");
    assert!(
        held.contains("ref-of"),
        "an amount is kept by the id: {held}"
    );
}

const HOT: &str = "trait Hot {
    fn heat() -> int
}

component Stove: Hot {
    fn heat() -> int {
        return 3
    }
}
";

const KEEPER: &str = "component Keeper {
    var kept: [Hot] = []
    var seen = 0

    on use(by) {
        seen = kept.count
    }
}
";

/// A thing kept as a list's item drops out of the list once its entity is gone, as
/// the run reads the list (X7).
#[test]
fn a_gone_thing_drops_out_of_a_kept_list() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hot.pta", HOT), ("keeper.pta", KEEPER)]));
    let mut h = Scripted::new();
    h.server = true;
    // Three things: an entity's (case 0), offer 77, lasting ids 1001, 1002 (gone)
    // and 1003, by stale handles.
    let mut start = Bytes::default().uint(3);
    for (handle, id) in [(11u64, 1001u64), (12, 1002), (13, 1003)] {
        start = start.uint(0).uint(77).uint(handle).uint(id);
    }
    h.parts.insert((4, part("keeper")), start.int(0).done());
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let found = match args[0].i64() {
            1001 => Some(111u64),
            1003 => Some(113),
            _ => None,
        };
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(found.is_some()));
        cx.u64(rp + 16, found.unwrap_or(0));
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![Val::I64(100)])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Keeper", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("keeper"))].clone();
    // Two left, 1002's gone, and the count read is theirs.
    let mut want = Bytes::default().uint(2);
    let first = after[1..].starts_with(&Bytes::default().uint(0).uint(77).uint(11).done());
    let handle = if first { 11 } else { 111 };
    want = want.uint(0).uint(77).uint(handle).uint(1001);
    want = want.uint(0).uint(77).uint(113).uint(1003);
    assert_eq!(after, want.int(2).done(), "the gone thing left out");
}
