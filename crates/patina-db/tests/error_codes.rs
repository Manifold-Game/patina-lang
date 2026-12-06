//! Error codes the catalogue (`docs/reference/errors/`) describes and only its own
//! examples named: each is asserted here where the catalogue says it fires, with
//! the line and the words it is at. A build of the catalogue's fixed form is clean.
//! Fails without an engine.

mod review_sema_support;

use patina_db::Db;
use patina_manifold::package::ShapeLedger;
use patina_syntax::LineIndex;
use review_sema_support::{assets, backend};

/// A mod's script, data files (path under `data/`, text) and shape ledger.
#[derive(Default)]
struct Mod<'a> {
    script: &'a str,
    data: &'a [(&'a str, &'a str)],
    /// Block definitions (path under `assets/`, text).
    blocks: &'a [(&'a str, &'a str)],
    ledger: &'a str,
    /// The surfaces of the mod's dependencies.
    deps: Vec<patina_sema::Interface>,
}

/// Every error of `m`'s build: its code, line and the words it is at.
fn errors(m: Mod<'_>) -> Option<Vec<(&'static str, u32, String)>> {
    let backend = backend()?;
    let mut db = Db::new(std::sync::Arc::clone(&backend));
    let mut known = assets();
    for (path, text) in m.data {
        let path = format!("data/{path}");
        if patina_manifold::brain_defs::is_brain_file(&path) {
            known.add_brain_data(patina_manifold::brain_defs::read(
                &path,
                text,
                &backend.slots,
            ));
        }
        db.set_data(&path["data/".len()..], text.to_string());
    }
    for (path, text) in m.blocks {
        let def = patina_manifold::block_defs::read(&format!("assets/{path}"), text)
            .expect("a block's definition");
        known.add_block(def);
    }
    patina_manifold::brain_defs::add_engine_kinds(&mut known);
    db.set_assets(known);
    db.set_interfaces(m.deps);
    db.set_file("scripts/p.pta", m.script.to_string());
    let ledger = ShapeLedger::parse(m.ledger).expect("the ledger reads");
    let b = db.build("game", &ledger);
    let index = LineIndex::new(m.script);
    Some(
        b.diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| {
                let token = m
                    .script
                    .get(d.range.start as usize..d.range.end as usize)
                    .unwrap_or("")
                    .to_string();
                (d.code, index.line_col(d.range.start).line, token)
            })
            .collect(),
    )
}

/// `m` fails with `code` alone, at `line` on words starting `token`.
fn fails(m: Mod<'_>, code: &str, line: u32, token: &str) {
    let Some(e) = errors(m) else { return };
    assert_eq!(e.len(), 1, "one error wanted: {e:#?}");
    let (c, l, t) = &e[0];
    assert_eq!((*c, *l), (code, line), "{e:#?}");
    assert!(t.starts_with(token), "at {t:?}, not {token:?}");
}

/// `m` builds with no error.
fn clean(m: Mod<'_>) {
    let Some(e) = errors(m) else { return };
    assert!(e.is_empty(), "no error wanted: {e:#?}");
}

fn script(s: &str) -> Mod<'_> {
    Mod {
        script: s,
        ..Mod::default()
    }
}

// ---- P05: handlers ----------------------------------------------------------------

#[test]
fn p0507_an_input_handler_names_an_asset_that_isnt_an_action() {
    fails(
        script(
            "component Spellbook {
    var casts = 0

    on press(@base:frost_cast) {
        casts += 1
    }
}
",
        ),
        "P0507",
        4,
        "@base:frost_cast",
    );
}

#[test]
fn p0509_a_press_that_names_no_action() {
    fails(
        script(
            "component Spellbook {
    var casts = 0

    on press {
        casts += 1
    }
}
",
        ),
        "P0509",
        4,
        "press",
    );
    clean(script(
        "component Spellbook {
    var casts = 0

    on press(@game:cast) {
        casts += 1
    }
}
",
    ));
}

// ---- P08: waits, requests and predicted code --------------------------------------

const CROW_BRAIN: &str = "Brain(
    id: \"game:crow\",
    kind: Some(Full(activities: [
        (id: \"game:roost\", tree: \"game:crow_roost\", rank: Fixed(1), targets: None,
         considerations: [(input: Script(\"tiredness\"), max: 1.0)]),
    ])),
)

StateTree(
    id: \"game:crow_roost\",
    root: State(name: \"roost\", tasks: [Script(\"settle\")]),
)
";

#[test]
fn p0820_a_wait_for_a_host_event_other_than_arrived() {
    let data = [("brains/crow.brain.ron", CROW_BRAIN)];
    fails(
        Mod {
            script: "component Crow {
    needs brain: Brain
    let sleepiness = 0.4
    var roosts = 0

    fn count_roosts() {
        wait brain.activity_changed
        roosts += 1
    }

    fn tiredness() -> float {
        return sleepiness
    }

    fn settle() -> Outcome {
        wait 3s
        return .done
    }
}
",
            data: &data,
            ..Mod::default()
        },
        "P0820",
        7,
        "brain.activity_changed",
    );
    clean(Mod {
        script: "component Crow {
    needs brain: Brain
    let sleepiness = 0.4
    var roosts = 0

    on brain.activity_changed(from: Activity?, to: Activity?) {
        if to == @game:roost {
            roosts += 1
        }
    }

    fn tiredness() -> float {
        return sleepiness
    }

    fn settle() -> Outcome {
        wait 3s
        return .done
    }
}
",
        data: &data,
        ..Mod::default()
    });
}

/// A block's code has no entity an event is about.
#[test]
fn p0820_a_wait_in_a_blocks_code() {
    fails(
        Mod {
            script: "block Bell {
    event rung

    fn ring() {
        wait rung
    }
}
",
            blocks: &[(
                "blocks/bell.block.ron",
                "Block(
    name: \"game:bell\",
    properties: [],
)
",
            )],
            ..Mod::default()
        },
        "P0820",
        5,
        "rung",
    );
}

/// Another mod's component's event is raised under its own key, which a wait doesn't
/// name: a needed dependency's `pub event` is heard by a handler, not waited for.
#[test]
fn p0820_a_wait_for_a_dependencys_event() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(std::sync::Arc::clone(&backend));
    db.set_assets(assets());
    db.set_file(
        "scripts/doors.pta",
        "pub component Hinge {
    var open = false
    pub event opened
    pub fn toggle() {
        open = !open
        if open { emit opened }
    }
}
"
        .to_string(),
    );
    let b = db.build("doors", &Default::default());
    assert!(
        !b.diagnostics.iter().any(|d| d.is_error()),
        "the door mod builds"
    );
    let surface = db.interface("doors");
    let src = "component Runner {
    needs hinge: Hinge
    var swung = false

    fn watch() {
        wait hinge.opened
        swung = true
    }
}
";
    fails(
        Mod {
            script: src,
            deps: vec![surface],
            ..Mod::default()
        },
        "P0820",
        6,
        "hinge.opened",
    );
}

/// A brain's task can't wait for an event, by its hook rule: P0492, not P0820.
#[test]
fn p0492_a_brains_task_waiting_for_an_event() {
    let data = [("brains/crow.brain.ron", CROW_BRAIN)];
    fails(
        Mod {
            script: "component Crow {
    needs brain: Brain
    let sleepiness = 0.4
    event roosted

    fn tiredness() -> float {
        return sleepiness
    }

    fn settle() -> Outcome {
        wait roosted
        return .done
    }
}
",
            data: &data,
            ..Mod::default()
        },
        "P0492",
        11,
        "",
    );
}

/// A placed thing's event: a handler hears it (`on listing.bought`), a wait is
/// refused with P0820's words [O4 closed, 2026-12-04].
#[test]
fn p0820_a_wait_for_a_placed_things_event() {
    fails(
        script(
            "component Listing {
    pub event bought(buyer: Player)
}

component Stall {
    let listing: Listing
    var sold = 0

    fn watch() {
        wait listing.bought
        sold += 1
    }
}
",
        ),
        "P0820",
        10,
        "listing.bought",
    );
    clean(script(
        "component Listing {
    pub event bought(buyer: Player)
}

component Stall {
    let listing: Listing
    var sold = 0

    on listing.bought(buyer: Player) {
        sold += 1
    }
}
",
    ));
}

#[test]
fn p0865_client_code_sends_a_record() {
    fails(
        script(
            "pub data Order in \"orders/\"

pub struct Order {
    id: string
    count: int
}

component Shop {
    sync var sold = 0

    on request buy(player: Player, order: Order) {
        sold += order.count
    }
}

client component ShopHud {
    var sent = false

    on frame {
        if sent {
            return
        }
        requests.send(Shop.buy, order: \"game:gift_box\")
        sent = true
    }
}
",
        ),
        "P0865",
        23,
        "",
    );
}

#[test]
fn p0831_server_outside_a_predicted_handler() {
    fails(
        script(
            "component Bell {
    sync var rings = 0

    on use(by: Player) {
        server { rings += 1 }
    }
}
",
        ),
        "P0831",
        5,
        "server",
    );
}

#[test]
fn p0837_predicted_code_emits_an_event() {
    fails(
        script(
            "component Grapple {
    sync var anchored = false
    event hooked

    predicted on press(@game:grapple) {
        anchored = true
        emit hooked
    }
}
",
        ),
        "P0837",
        7,
        "emit hooked",
    );
    clean(script(
        "component Grapple {
    sync var anchored = false
    event hooked

    predicted on press(@game:grapple) {
        anchored = true
        server { emit hooked }
    }
}
",
    ));
}

#[test]
fn p0839_a_motions_end_heard_without_predicted() {
    fails(
        script(
            "component Grapple {
    sync var anchored = false

    on entity.motion.ended {
        anchored = false
    }
}
",
        ),
        "P0839",
        4,
        "",
    );
    clean(script(
        "component Grapple {
    sync var anchored = false

    predicted on entity.motion.ended {
        anchored = false
    }
}
",
    ));
}

#[test]
fn p0840_server_inside_server() {
    fails(
        script(
            "component Grapple {
    sync var anchored = false
    var uses = 0

    predicted on press(@game:grapple) {
        anchored = true
        server {
            uses += 1
            server { make_noise(loudness: 24) }
        }
    }
}
",
        ),
        "P0840",
        9,
        "server",
    );
}

#[test]
fn p0843_a_local_from_outside_server_set_inside_it() {
    fails(
        script(
            "component Grapple {
    sync var anchored = false

    predicted on press(@game:grapple) {
        var noise = 0
        anchored = true
        server {
            noise = 24
            make_noise(loudness: noise)
        }
    }
}
",
        ),
        "P0843",
        8,
        "noise",
    );
}

// ---- P09: upgrades -----------------------------------------------------------------

#[test]
fn p0960_a_component_with_two_upgrades() {
    fails(
        script(
            "component Oven {
    var heat = 0
    var baked = 0

    upgrade(old) {
        heat = 20
    }

    upgrade(old) {
        baked = 0
    }
}
",
        ),
        "P0960",
        9,
        "upgrade",
    );
}

#[test]
fn p0961_was_names_a_member_still_there() {
    fails(
        script(
            "component Conveyor {
    var speed = 1.0
    var load = 0.0 was speed
}
",
        ),
        "P0961",
        3,
        "speed",
    );
}

#[test]
fn p0962_two_vars_give_one_old_name() {
    fails(
        script(
            "component Conveyor {
    var load = 0.0 was items_on_belt
    var weight = 0.0 was items_on_belt
}
",
        ),
        "P0962",
        3,
        "items_on_belt",
    );
}

const OVEN_LEDGER: &str = "oven 1 heat:int\n";

#[test]
fn p0963_old_asked_for_a_var_no_release_saved() {
    fails(
        Mod {
            script: "component Oven {
    var heat = 0
    var target_heat = 0

    upgrade(old) {
        if let h = old.haet {
            target_heat = h
        }
    }
}
",
            ledger: OVEN_LEDGER,
            ..Mod::default()
        },
        "P0963",
        6,
        "",
    );
}

#[test]
fn p0964_an_older_copys_var_read_as_always_there() {
    fails(
        Mod {
            script: "component Oven {
    var heat = 0
    var target_heat = 0

    upgrade(old) {
        target_heat = old.heat
    }
}
",
            ledger: OVEN_LEDGER,
            ..Mod::default()
        },
        "P0964",
        6,
        "old.heat",
    );
    clean(Mod {
        script: "component Oven {
    var heat = 0
    var target_heat = 0

    upgrade(old) {
        target_heat = old.heat ?? 0
    }
}
",
        ledger: OVEN_LEDGER,
        ..Mod::default()
    });
}

#[test]
fn p0965_old_used_as_a_value() {
    fails(
        Mod {
            script: "component Oven {
    var heat = 0
    var target_heat = 0

    upgrade(old) {
        if let before = old {
            target_heat = before.heat
        }
    }
}
",
            ledger: OVEN_LEDGER,
            ..Mod::default()
        },
        "P0965",
        6,
        "old",
    );
}

#[test]
fn p0967_an_upgrade_sets_a_var_that_isnt_plain() {
    fails(
        script(
            "component Round {
    var wave = 0
    var waves: Task? = none

    upgrade(old) {
        waves = none
        wave = 1
    }
}
",
        ),
        "P0967",
        6,
        "waves",
    );
}
