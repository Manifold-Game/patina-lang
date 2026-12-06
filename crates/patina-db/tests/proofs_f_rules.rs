//! Decided rules of docs/decisions.md (decision-proofs, unit r6/proofs-1) that the
//! build shows: what a mod's module imports, what its parts are declared as, and
//! what it refuses. Each mod is built from strings through every stage against
//! Manifold's real host bundle. Fails without an engine.

mod review_backend_support;

use patina_db::Build;
use review_backend_support::*;

/// The codes of `b`'s errors, in order (each said, should a test fail).
fn codes(b: &Build) -> Vec<&'static str> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{} {} ({})", d.code, d.message, d.file);
            d.code
        })
        .collect()
}

fn built(files: &[(&str, &str)]) -> Build {
    let backend = backend().expect("an engine");
    build_with(&backend, files, screens())
}

/// The corpus's catalog and the screens here: `@game:stall` about an entity,
/// `@game:hud` about the reader, `@game:roster` about a team.
fn screens() -> patina_sema::Assets {
    let mut a = assets();
    for (stem, text) in [("stall", STALL), ("hud", HUD), ("roster", ROSTER)] {
        patina_manifold::assets::add_screen_file(&mut a, MOD, stem, text);
    }
    a
}

/// The imports of the module `files` build to, as `interface#function`.
fn imports(files: &[(&str, &str)]) -> Vec<String> {
    let linked = linked(built(files));
    linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module.split('@').next().unwrap_or(""), i.name))
        .collect()
}

// ---- Networking and UI: the UI binds to state [C5] ----------------------------------

const ROSTER: &str = r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Roster"),
    subject: Team("game:party"),
    root: Label(text: Literal("Roster")),
))"#;

const STALL: &str = r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Stall"),
    subject: Entity(with: "game:stall"),
    root: Label(text: Bind("game:stall.count")),
))"#;

const HUD: &str = r#"UiDocument(format_version: 1, root: Screen(
    title: Literal("Hud"),
    root: Label(text: Bind("me/game:stall.count")),
))"#;

/// Every way a script reaches a screen: open, close and ask, from server and client
/// code, a message and a notice.
const EVERY_SCREEN_CALL: &str = "component Stall {
    sync var count = 0

    on use(by: Player) {
        count += 1
        by.open_screen(@game:stall, on: entity)
        by.open_screen(@game:hud)
        if by.has_screen_open(@game:hud) {
            by.close_screen(@game:hud)
        }
        world.open_screen(@game:hud)
        if let party = by.team(@game:party) {
            party.open_screen(@game:roster)
        }
        by.tell(\"Opened {count}\", as: .hint)
    }
}

client component Peek {
    var shown = 0

    on frame {
        if entity == me {
            if shown == 0 {
                me.open_screen(@game:hud)
                me.notify(\"Peeked\", level: .warn)
                shown = 1
            }
            if me.has_screen_open(@game:hud) {
                me.close_screen(@game:hud)
            }
        }
    }
}
";

/// Scripts never push to the UI [C5]: a mod that uses every screen call, from
/// server and client code, links onto the engine's UI only to open, close and ask
/// about a screen and to put up a notice. Nothing it imports writes what a screen
/// shows; a screen reads synced state through its bindings.
#[test]
fn no_script_call_pushes_to_a_screen() {
    let all = imports(&[("stall.pta", EVERY_SCREEN_CALL)]);
    let ui: Vec<&String> = all
        .iter()
        .filter(|i| i.starts_with("manifold:ui/"))
        .collect();
    eprintln!("{ui:#?}");
    assert!(!ui.is_empty(), "the mod opens screens: {all:#?}");
    for i in &ui {
        let (iface, func) = i.split_once('#').unwrap();
        let asks_or_opens = func.starts_with("open")
            || func.starts_with("close")
            || func.starts_with("is-open")
            || func.starts_with("has-open");
        let notice = iface == "manifold:ui/client-ui" && func == "notify-bytes";
        assert!(
            asks_or_opens || notice,
            "`{i}` is neither opening, closing nor asking about a screen, nor a notice"
        );
    }
}

/// A team's screen is never opened from client code (P0868), in client code's own
/// words; the server opens it on the team.
#[test]
fn a_teams_screen_is_refused_from_client_code() {
    let src = "component Stall {
    sync var count = 0
}

client component Peek {
    on frame {
        me.open_screen(@game:roster)
    }
}
";
    let b = built(&[("stall.pta", src)]);
    assert_eq!(codes(&b), ["P0868"]);
    let (_, words) = first_error(&b);
    assert_eq!(
        words,
        "`@game:roster` is about a team: client code doesn't open one"
    );
}

// ---- Maps: a stack in an entry's row ------------------------------------------------

/// A unique value in a map is kept in the entry's own cell; the row shows a stack's
/// kind and count, and coins as 0 (the coins' half: `proofs_b_cells.rs`).
#[test]
fn a_stack_in_a_maps_row_shows_its_kind_and_count() {
    let backend = backend().expect("an engine");
    let src = "component Shelf {
    var stacks: [int: ItemStack] = [:]

    on use(by: Player) {
        stacks[1] = ItemStack.mint(@game:apple, count: 2, reason: \"shelf\")
    }
}
";
    let mut a = assets();
    a.add("item", "game:apple");
    let linked = linked(build_with(&backend, &[("shelf.pta", src)], a));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "shelf");
    let stacks = &schema.iter().find(|(n, _)| n == "stacks").unwrap().1;
    assert_eq!(
        kind(stacks),
        "List({key: I64, value: {kind: String, count: I64}})"
    );
}

/// An amount reaches a screen as its number: a synced amount var is declared as the
/// whole number it counts, the screen's to show as it shows any number. An enum whose
/// cases carry values can't be a component's var yet (P0407), so no screen shows one.
#[test]
fn an_amount_is_shown_as_its_number() {
    let backend = backend().expect("an engine");
    let src = "pub amount Coins

component Till {
    sync var gold: Coins = Coins.zero
}
";
    let linked = linked(build(&backend, &[("till.pta", src)]));
    let decls = declared(&backend, &linked);
    let schema = schema_of(&decls, "till--public");
    let gold = &schema.iter().find(|(n, _)| n == "gold").unwrap().1;
    assert_eq!(kind(gold), "U64");

    // Owner answer A9 (2026-12-05): an enum var whose cases carry values is kept
    // (the engine shows it as {case, values}); it no longer refuses with P0407.
    let src = "enum Why { ok, too_poor(need: int) }

component Till {
    sync var why: Why = .ok
}
";
    let errors: Vec<&str> = build(&backend, &[("till.pta", src)])
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

/// A field kind as the engine's schema writes it, shortly.
fn kind(v: &patina_host::Value) -> String {
    use patina_host::Value;
    match v {
        Value::Variant(n, inner) => match (n.as_str(), inner.as_deref()) {
            ("List", Some(i)) => format!("List({})", kind(i)),
            ("Record", Some(Value::List(fields))) => format!(
                "{{{}}}",
                fields
                    .iter()
                    .map(|f| format!("{}: {}", text(at(f, "name")), kind(at(f, "kind"))))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ("Enum", Some(Value::List(cases))) => format!(
                "Enum({})",
                cases
                    .iter()
                    .map(|c| {
                        let fields = items(at(c, "fields"));
                        if fields.is_empty() {
                            text(at(c, "name")).to_string()
                        } else {
                            format!(
                                "{}({})",
                                text(at(c, "name")),
                                fields
                                    .iter()
                                    .map(|f| format!(
                                        "{}: {}",
                                        text(at(f, "name")),
                                        kind(at(f, "kind"))
                                    ))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            ),
            (n, None) => n.to_string(),
            (n, Some(i)) => format!("{n}({})", kind(i)),
        },
        Value::Str(s) => s.clone(),
        other => format!("{other:?}"),
    }
}

// ---- Networking and UI: the code's own world [O8] -----------------------------------

const SPACE_OF: &str = "manifold:world/world-spaces#space-of";
const PRESSER: u64 = 7;

/// A hook whose server code reads its own world (a trace along a segment) and whose
/// predicted code traces its aim.
const HOOK: &str = "component Hook {
    sync var casts = 0
    sync var below = 0

    on every 1s {
        if let h = world.trace(from: entity.position, to: entity.position + 2m * .down) {
            below += 1
        }
    }

    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        casts += 1
    }
}
";

/// `world` is the world of the entity the code runs on, as the engine's `space-of`
/// says (server code's trace asks it); predicted code's world outside `server { }`
/// stays the default world on both machines, so the two agree: its trace goes to the
/// world `(0, 0)` and asks no one, even where the engine would name another. Client
/// code reads no world at all (P0854), so it has none but the default.
#[test]
fn predicted_code_keeps_the_default_world_on_both_machines() {
    let backend = backend().expect("an engine");
    let linked = linked(build(&backend, &[("hook.pta", HOOK)]));
    let names: Vec<String> = linked
        .pir
        .imports
        .iter()
        .map(|i| format!("{}#{}", i.module.split('@').next().unwrap_or(""), i.name))
        .collect();
    assert!(
        names.iter().any(|i| i == SPACE_OF),
        "server code asks which world its entity is in: {names:#?}"
    );
    for server in [true, false] {
        let mut h = patina_interp::scripted::Scripted::new();
        h.server = server;
        h.parts.insert((PRESSER, part("hook")), vec![]);
        h.parts.insert(
            (PRESSER, part("hook--public")),
            Bytes::default().int(0).int(0).done(),
        );
        let asked: std::rc::Rc<std::cell::RefCell<Vec<(i64, i64)>>> = Default::default();
        let seen = std::rc::Rc::clone(&asked);
        h.on("manifold:entity/entity#trace", move |cx, args| {
            seen.borrow_mut().push((args[0].i64(), args[1].i64()));
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 4, 0);
            Ok(vec![])
        });
        h.on("manifold:entity/entity#ref-of", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, args[0].i64() as u64);
            cx.u64(rp + 24, 70);
            Ok(vec![])
        });
        // Were it asked, the engine would name world (5, 6).
        h.on(SPACE_OF, |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 1);
            cx.u64(rp + 8, 5);
            cx.u64(rp + 16, 6);
            Ok(vec![])
        });
        let mut run = Run::new(&linked, h);
        run.predicted("Hook.press@game:grapple", PRESSER, Trigger::Press)
            .unwrap();
        assert_eq!(
            *asked.borrow(),
            [(0, 0)],
            "the default world, on the {}",
            if server {
                "server"
            } else {
                "presser's machine"
            }
        );
        assert!(
            run.host().asked(SPACE_OF).is_empty(),
            "no one is asked which world"
        );
    }
    // Client code reads no world: its `world.trace` is the server's.
    let client = "client component Gate {
    var n = 0

    on frame {
        if let h = world.trace(from: entity.position, to: entity.position + 2m * .down) {
            n += 1
        }
    }
}
";
    assert_eq!(codes(&built(&[("gate.pta", client)])), ["P0854"]);
}
