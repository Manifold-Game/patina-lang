//! Client code's real time and the screens it opens, and where a realm's screen is
//! heard closing (the owner's decisions of 2026-12-05, `docs/decisions.md`: "What
//! client code reads", "Client code can open a screen about what its machine already
//! has", screens' `open_screen` and `on screen_closed`). Against Manifold's real host
//! bundle, each feature set as an engine with or without it would say; without an
//! engine they fail (`review_driver_support/engine.rs`).
//!
//! - `now()` in client code is this machine's clock where the engine answers
//!   `world-time.now-ms` on a client (`sides` `both`), and P0854 where it doesn't.
//! - Client code opening a screen about an entity is refused (P0891) when the
//!   screen's bindings show a `sync(viewers)` var, and allowed otherwise.
//! - `open_screen(@s, on: x)`: `x` carries what the screen's document needs
//!   (`subject: Entity(with: …)`), or P0212.
//! - A mod that hears screens close and knows a realm's screen isn't built for an
//!   engine that doesn't name the realm's carrier (`realm_screen_closed`).

mod review_backend_support;

use std::sync::Arc;

use patina_host::HostBundle;
use patina_manifold::Backend;
use review_backend_support::*;

/// The engine's bundle with `World.now` working on `sides`, and `features` on or off.
fn backend_where(now_sides: &str, features: &[(&str, bool)]) -> Arc<Backend> {
    let mut bundle =
        HostBundle::read_manifold_checkout(&engine().expect("an engine")).expect("the host bundle");
    bundle
        .description
        .kinds
        .get_mut("World")
        .and_then(|k| k.members.get_mut("now"))
        .expect("the host describes `World.now`")
        .sides = now_sides.to_string();
    for (f, on) in features {
        if *on {
            bundle.description.features.insert((*f).to_string(), true);
        } else {
            bundle.description.features.remove(*f);
        }
    }
    Arc::new(Backend::new(bundle).expect("the backend"))
}

/// The errors of a build as (code, the text each points at).
fn errors(b: &patina_db::Build, src: &str) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code,
                src.get(d.range.start as usize..d.range.end as usize)
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect()
}

// ---- Real time in client code --------------------------------------------------------

const COUNTDOWN: &str = "component Sale {
    sync var ends: Moment? = none

    on use(by: Player) {
        ends = now() + 30s
    }
}

client component Countdown {
    needs sale: Sale

    on frame(dt: time) {
        if let ends = sale.ends {
            if ends - now() > 0s {
                draw.ring(at: entity.position, normal: entity.position, radius: 1m)
            }
        }
    }
}
";

/// Client code reads real time where the engine answers it on a player's machine:
/// it builds, and its frame asks `world-time.now-ms`; where the engine answers it on
/// the server only, `now()` in client code is P0854 at the call [P6; the owner's
/// decision, 2026-12-05].
#[test]
fn client_code_reads_this_machines_real_time_where_the_engine_answers_it() {
    let both = backend_where("both", &[]);
    let l = linked(build(&both, &[("sale.pta", COUNTDOWN)]));
    assert!(
        l.pir
            .imports
            .iter()
            .any(|i| i.module.starts_with("manifold:world/world-time") && i.name == "now-ms"),
        "the module asks the engine's real time"
    );
    let server = backend_where("server", &[]);
    let b = build(&server, &[("sale.pta", COUNTDOWN)]);
    let got = errors(&b, COUNTDOWN);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0854", "{got:?}");
    assert!(got[0].1.starts_with("now"), "at the call: {got:?}");
}

/// The engine this suite runs against answers real time on a player's machine, as its
/// host description says (`function-sides`).
#[test]
fn the_engine_says_it_answers_real_time_on_a_players_machine() {
    let b = backend().expect("an engine");
    let now = b
        .bundle
        .description
        .member("World", "now")
        .expect("`World.now`");
    assert_eq!(now.sides, "both");
}

// ---- Screens client code opens -------------------------------------------------------

/// The test mod's assets with its screens as their documents say: `game:bids` shows a
/// stall's `sync(viewers)` bids, `game:price` its synced price, both about an entity
/// with a stall; `game:board` is about the world.
fn stall_assets() -> patina_sema::Assets {
    let mut a = assets();
    let screens = [
        (
            "bids",
            r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Bids"),
    subject: Entity(with: "game:stall"),
    root: Label(text: Bind("game:stall.bids")),
))"#,
        ),
        (
            "price",
            r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Price"),
    subject: Entity(with: "game:stall"),
    root: VBox(children: [
        Label(text: Bind("game:stall.price")),
        Label(text: Bind("me/game:stall.price")),
    ]),
))"#,
        ),
        (
            "board",
            r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Board"),
    subject: World,
    root: Label(text: Literal("The board")),
))"#,
        ),
    ];
    for (stem, text) in screens {
        patina_manifold::assets::add_screen_file(&mut a, MOD, stem, text);
    }
    a
}

const STALL: &str = "component Stall {
    sync(viewers) var bids = 0
    sync var price = 3
}

component Bench {
    sync var seats = 2
}
";

fn client_opens(line: &str) -> (patina_db::Build, String) {
    let src = format!(
        "{STALL}
client component StallHud {{
    needs stall: Stall

    on frame(dt: time) {{
        {line}
    }}
}}
"
    );
    let backend = backend().expect("an engine");
    (
        build_with(&backend, &[("stall.pta", &src)], stall_assets()),
        src,
    )
}

/// Client code opens a screen about an entity only when the screen shows what this
/// machine has: one whose bindings read a `sync(viewers)` var is P0891 at the screen,
/// one showing synced state builds, and so does one about the world [P6; the owner's
/// decision, 2026-12-05].
#[test]
fn client_code_opens_no_screen_that_shows_viewers_state() {
    let (b, src) = client_opens("me.open_screen(@game:bids, on: entity)");
    let got = errors(&b, &src);
    assert_eq!(got, [("P0891", "@game:bids".to_string())], "{got:?}");
    let words = &b
        .diagnostics
        .iter()
        .find(|d| d.code == "P0891")
        .unwrap()
        .message;
    assert!(words.contains("`Stall.bids`"), "{words}");
    for line in [
        "me.open_screen(@game:price, on: entity)",
        "me.open_screen(@game:board)",
    ] {
        let (b, src) = client_opens(line);
        assert!(
            errors(&b, &src).is_empty(),
            "{line}: {:?}",
            errors(&b, &src)
        );
        assert!(b.linked.is_some(), "{line}");
    }
    // Server code opens it: the server sends the viewers what it shows.
    let server = format!(
        "{STALL}
component Seller {{
    on request look(player: Player) {{
        player.open_screen(@game:bids, on: entity)
    }}
}}
"
    );
    let backend = backend().expect("an engine");
    let b = build_with(&backend, &[("stall.pta", &server)], stall_assets());
    let got = errors(&b, &server);
    // `Seller` carries no `Stall`: that is `on:`'s check, below, not this one.
    assert!(got.iter().all(|(code, _)| *code != "P0891"), "{got:?}");
}

/// `open_screen(@s, on: x)` takes an entity with what the screen's document needs: a
/// parameter without the `with` is P0212 there, one with it builds, and so does the
/// run's own entity when it is the component the screen is about [C5].
#[test]
fn on_carries_what_the_screen_needs() {
    let backend = backend().expect("an engine");
    let opens = |body: &str| {
        let src = format!("{STALL}\n{body}");
        let b = build_with(&backend, &[("stall.pta", &src)], stall_assets());
        (errors(&b, &src), b.linked.is_some())
    };
    let (got, _) = opens(
        "component Seller {
    pub fn show(player: Player, other: Entity) {
        player.open_screen(@game:price, on: other)
    }
}
",
    );
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0212", "{got:?}");
    assert_eq!(got[0].1, "other", "at the parameter: {got:?}");
    let (got, built) = opens(
        "component Seller {
    pub fn show(player: Player, other: Entity with Stall) {
        player.open_screen(@game:price, on: other)
    }
}
",
    );
    assert!(got.is_empty() && built, "{got:?}");
    // What a query found carries what it asked for: a bench is no stall.
    let (got, _) = opens(
        "component Seller {
    on request look(player: Player) {
        for b in world.all(Bench) {
            player.open_screen(@game:price, on: b)
        }
    }
}
",
    );
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "P0212", "{got:?}");
    let (got, built) = opens(
        "component Seller {
    on request look(player: Player) {
        for s in world.all(Stall) {
            player.open_screen(@game:price, on: s)
        }
    }
}

component Booth {
    needs stall: Stall

    on use(by: Player) {
        by.open_screen(@game:price, on: entity)
    }
}
",
    );
    assert!(got.is_empty() && built, "{got:?}");
}

// ---- A realm's screen closing --------------------------------------------------------

/// A mod that hears screens close and knows a screen about a realm isn't built for an
/// engine that doesn't name the realm's carrier as the close's subject: there the
/// realm's components would never hear it. With `realm_screen_closed` it builds
/// [C5; the owner's decision, 2026-12-05].
#[test]
fn a_realms_screen_close_needs_an_engine_that_names_the_realms_carrier() {
    let src = "component Lodge {
    sync var closes = 0

    on request show(player: Player) {
        player.open_screen(@game:lodge)
    }

    on screen_closed(player: Player, screen: Screen) {
        closes += 1
    }
}
";
    let build_on = |backend: &Arc<Backend>| {
        let mut a = assets();
        patina_manifold::assets::add_screen_file(
            &mut a,
            MOD,
            "lodge",
            r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Lodge"),
    subject: Realm,
    root: Label(text: Literal("The lodge")),
))"#,
        );
        build_with(backend, &[("lodge.pta", src)], a)
    };
    linked(build_on(&backend_where(
        "both",
        &[("realm_screen_closed", true)],
    )));
    let b = build_on(&backend_where("both", &[("realm_screen_closed", false)]));
    assert!(b.linked.is_none(), "not built");
    let said: Vec<String> = b.diagnostics.iter().map(|d| d.message.clone()).collect();
    assert!(
        said.iter().any(|m| m.contains("`realm_screen_closed`")),
        "{said:#?}"
    );
}

// ---- A dependency's screen [A5; the owner's decision, 2026-12-05] -------------------

/// A mod's surface marks each `sync(viewers)` var of its components, `pub` or not
/// (`// viewers Stall.bids`), so a dependent's client code opening the dependency's
/// screen that shows one is P0891 too; the dependency's screen showing synced state
/// still opens.
#[test]
fn client_code_opens_no_dependencys_screen_that_shows_its_viewers_state() {
    let Some(backend) = backend() else { return };
    // The provider `market`: a stall whose bids only the screen's viewers have, and
    // its two screens.
    let mut db = patina_db::Db::new(Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/market.pta",
        "pub component Stall {
    sync(viewers) var bids = 0
    sync var price = 3
}
"
        .to_string(),
    );
    let b = db.build("market", &Default::default());
    assert!(!b.has_errors(), "{:#?}", b.diagnostics);
    let surface = db.interface("market");
    assert!(
        surface.text.contains("// viewers Stall.bids\n"),
        "{}",
        surface.text
    );
    assert!(!surface.text.contains("// viewers Stall.price"));
    // The dependent reads the provider's screens as it reads its folder.
    let mut a = assets();
    for (stem, bind) in [
        ("bids", "market:stall.bids"),
        ("price", "market:stall.price"),
    ] {
        patina_manifold::assets::add_screen_file(
            &mut a,
            "market",
            stem,
            &format!(
                r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Stall"),
    subject: Entity(with: "market:stall"),
    root: Label(text: Bind("{bind}")),
))"#
            ),
        );
    }
    let open = |line: &str| {
        let src = format!(
            "client component StallHud {{
    on frame(dt: time) {{
        {line}
    }}
}}
"
        );
        let mut db = patina_db::Db::new(Arc::clone(&backend));
        db.set_assets(a.clone());
        db.set_file("scripts/game.pta", src.clone());
        db.set_interfaces(vec![surface.clone()]);
        let b = db.build("game", &Default::default());
        (errors(&b, &src), b)
    };
    let (got, b) = open("me.open_screen(@market:bids, on: entity)");
    assert_eq!(got, [("P0891", "@market:bids".to_string())], "{got:?}");
    let words = &b
        .diagnostics
        .iter()
        .find(|d| d.code == "P0891")
        .unwrap()
        .message;
    assert!(words.contains("`market:stall.bids`"), "{words}");
    let (got, _) = open("me.open_screen(@market:price, on: entity)");
    assert!(got.is_empty(), "{got:?}");
}
