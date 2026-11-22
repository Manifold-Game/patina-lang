//! Rung 10 end to end, in a headless Manifold server: the auction house of
//! `examples/scripts/05-auction-house` with its coin purse and mail, as the test mod
//! `tests/mods/patina-auction`, on a stall three players stand by (open question
//! 13), on a floor so they stay within the stall's reach. A test-only faucet on the
//! stall gives a player coins. Each test is one of the rung's (its spec, stage 8):
//!
//! - `a_player_lists_an_item`: the slot empties, the listing is in the map and its
//!   stack in the listing's cell, and the seller is told. A request whose values are
//!   not the handler's is dropped: nothing runs.
//! - `a_tampered_sell_changes_nothing`: a price of 0, values of the wrong kind, and
//!   an eleventh listing (refused with its words) leave the bag and the map as they
//!   were.
//! - `a_buyer_buys`: the buyer pays, 5% is burned as "auction fee", the rest reaches
//!   the seller at once, the item is in the buyer's bag, the listing and its cell
//!   are gone, the buyer is told.
//! - `each_failed_purchase_says_why_and_changes_nothing`: `.gone`, `.own_listing`,
//!   `.too_poor(need)`, `.bag_full`.
//! - `two_buyers_on_one_tick`: the second is told "Someone else got there first."
//! - `a_listing_expires_and_goes_home`: to a seller who is here at once; to one who
//!   is away when they come back; for one whose bag is full, it waits in the mail.
//! - `an_offline_seller_is_paid_when_they_come_back`: the coins wait in the mail
//!   through a save and a restart.
//! - `a_restart_keeps_the_house`: the listings, their cells and `next_id`.
//! - `a_live_edit_keeps_the_listings`: a changed message reaches the next sale; a
//!   field added to `Listing` keeps every listing and its item.
//! - `nothing_is_made_or_lost`: each item kind's count and the coins' total, but
//!   for the fee burned, over sells, buys, failures and expiries.
//! - `a_place_that_does_not_fit_after_its_check`: two purchases in one tick into a
//!   bag with room for one: the second's check sees the first's items (E2).
//! - `the_house_under_load_and_its_257th_listing`: stage 9's numbers, and the
//!   257th listing (the most cells an entity holds is 256).

mod support;

use std::path::{Path, PathBuf};

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, body_of, copy_sources, player_pack, reload, repo, spawn, write};

const MOD_ID: &str = "patina-auction";
const HOUSE: &str = "patina-auction:auction_house";
const FAUCET: &str = "patina-auction:faucet";
/// The purse is base-items' (ladder-on-base): its owner-synced part.
const OWNER_PART: &str = "base:coin_purse--owner";
const APPLE: &str = "patina-auction:apple";
const PEBBLE: &str = "patina-auction:pebble";
const FLOOR: &str = "patina-e2e-player:floor";
const PLAYERS: [&str; 3] = ["ada", "bo", "cy"];

/// Test-only: a request that pays its sender `n` coins.
const FAUCET_SRC: &str = "component Faucet {
    on request coins(player: Player with CoinPurse, n: int) {
        player.CoinPurse.earn(n, from: \"test faucet\")
    }
}
";

const STALL: &str = r#"Archetype(id: "patina-auction:stall", persistence: Saved,
    components: {
        "manifold-sim:position": (),
        "patina-auction:auction_house": (),
        "patina-auction:auction_house--public": (),
        "patina-auction:faucet": (),
    })
"#;

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// The connection and the durable id of the player whose body `body` is.
fn who(server: &mut Server, body: u64) -> (u64, [u8; 16]) {
    server
        .with_world(move |world| {
            let body = Entity::from_bits(body).unwrap().0;
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .iter()
                .find(|e| e.player_entity == Some(body))
                .map(|e| (e.player_id, e.persistent_uuid.0))
        })
        .unwrap()
        .expect("a connected player")
}

/// A request with `bytes` from the player whose body is `body` to `component` on
/// `stall`, as the engine's checks take one from a client.
fn submit(
    server: &mut Server,
    body: u64,
    stall: u64,
    component: &'static str,
    name: &'static str,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let (peer, player) = who(server, body);
    server
        .with_world(move |world| {
            let subject = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(stall).unwrap(),
            );
            manifold_server_state::script_host::requests::submit(
                world, peer, player, subject, component, name, bytes, false,
            )
            .map_err(|e| format!("{e:?}"))
        })
        .unwrap()
}

/// Ints as client code writes them: zigzag varints.
fn ints(values: &[i64]) -> Vec<u8> {
    let mut out = Vec::new();
    for n in values {
        let mut v = ((n << 1) ^ (n >> 63)) as u64;
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    }
    out
}

/// How many items of `kind` the bag of the body `body` holds.
fn holds(server: &mut Server, body: u64, kind: &'static str) -> u64 {
    server
        .with_world(move |world| {
            manifold_server_state::items::query::count_on(
                world,
                Entity::from_bits(body).unwrap(),
                kind,
                &manifold_item::ops::SectionSel::All,
            )
        })
        .unwrap()
        .unwrap_or(0)
}

/// How many items of `kind` every loaded entity's cells hold.
fn in_cells(server: &mut Server, kind: &'static str) -> u128 {
    server
        .with_world(move |world| {
            manifold_server_state::items::cells::cell_totals(world)
                .get(&format!("item {kind}"))
                .copied()
                .unwrap_or(0)
        })
        .unwrap()
}

/// A purse's balance, as its owner-synced mirror holds it.
fn balance(server: &mut Server, body: u64) -> u64 {
    support::varint(&support::part(server, body, OWNER_PART), &mut 0)
}

/// Put `count` of `kind` in the named player's bag, as a rule does.
fn give(server: &mut Server, name: &'static str, kind: &'static str, count: u32) {
    server
        .with_world(move |world| {
            manifold_server_state::items::probe::give(world, name, kind, count)
        })
        .unwrap()
        .expect("the items are given");
}

/// The item ledger's burns: those not yet written to the store, as text, and how
/// many it has had since the boot.
fn burns(server: &mut Server) -> (Vec<String>, u64) {
    server
        .with_world(|world| {
            let ledger = world.resource::<manifold_server_state::items::ItemLedger>();
            let unwritten = ledger
                .entries()
                .filter(|e| {
                    matches!(
                        e.body,
                        manifold_item::ledger::LedgerBody::Burn { .. }
                            | manifold_item::ledger::LedgerBody::BurnAggregate { .. }
                    )
                })
                .map(|e| format!("{:?}", e.body))
                .collect();
            (unwritten, ledger.tally().burns)
        })
        .unwrap()
}

/// Move the world's real time a day and an hour on.
fn a_day_later(server: &mut Server) {
    server
        .with_world(|world| {
            let tick = manifold_server_state::teams::current_tick(world);
            let hz = manifold_engine::TickRate::of(world).hz;
            let rt = world.resource_mut::<manifold_engine::world::RealTime>();
            let now = rt.at(tick, hz);
            rt.reanchor(now + 25 * 3_600_000, tick, hz);
        })
        .unwrap();
}

fn serve(dir: &Path, content: &Path, players: &Path, saves: &Path) -> Server {
    let mut test = ModTest::at(dir).with_dev_mod(content);
    for d in support::base_packs(&["base-items"]) {
        test = test.with_dev_mod(d);
    }
    test.with_dev_mod(players)
        .boot()
        .expect("the mod boots")
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(saves.to_path_buf())
                .fill_block(FLOOR),
        )
        .expect("a development session")
}

/// A running game: the server, its players, the stall, and what it was built from.
struct Game {
    server: Server,
    clients: Vec<(&'static str, Client)>,
    session: Session,
    stall_id: u64,
    stand: glam::Vec3,
    second: u32,
    /// Requests sent in each one's rate window: five a second, by player and name.
    sent: std::collections::BTreeMap<(&'static str, &'static str), u32>,
    dir: PathBuf,
    content: PathBuf,
    players: PathBuf,
    saves: PathBuf,
    _tmp: tempfile::TempDir,
}

impl Game {
    fn boot() -> Game {
        Game::boot_with(|house| house)
    }

    /// [`Game::boot`], the auction house's source edited by `edit` first.
    fn boot_with(edit: impl Fn(String) -> String) -> Game {
        Game::boot_custom(edit, None)
    }

    /// [`Game::boot_with`], each player's bag `slots` slots when given (else the
    /// mod's satchel of six).
    fn boot_custom(edit: impl Fn(String) -> String, slots: Option<u32>) -> Game {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join(MOD_ID);
        copy_sources(MOD_ID, &dir);
        write(&dir, "scripts/faucet.pta", FAUCET_SRC);
        write(&dir, "data/archetypes/stall.ron", STALL);
        let layout = match slots {
            None => "patina-auction:satchel",
            Some(n) => {
                let satchel =
                    std::fs::read_to_string(dir.join("data/container_layouts/satchel.ron"))
                        .expect("the satchel's layout");
                let hold = satchel
                    .replace("patina-auction:satchel", "patina-auction:hold")
                    .replace("List(6)", &format!("List({n})"));
                assert_ne!(hold, satchel);
                write(&dir, "data/container_layouts/hold.ron", &hold);
                "patina-auction:hold"
            }
        };
        let content = repo().join("tests/mods/test-patina");
        // The purse and the mail are base-items' (ladder-on-base).
        let with: Vec<PathBuf> = std::iter::once(content.clone())
            .chain(support::base_packs(&["base-items"]))
            .collect();
        let mut session = Session::open(&dir, &with);
        let house = edit(session.file("auction_house.pta"));
        session
            .save("auction_house.pta", &house)
            .expect("the auction house compiles");
        let players = tmp.path().join("patina-e2e-player");
        player_pack(
            &players,
            "patina-e2e-player",
            &[
                "base:coin_purse",
                "base:coin_purse--owner",
                &format!("\"manifold-item:container\": (layout: \"{layout}\")"),
            ],
            true,
        );
        let saves = tmp.path().join("saves");
        let mut server = serve(&dir, &content, &players, &saves);
        let second = support::tick_rate(&mut server) + 1;
        let mut g = Game {
            server,
            clients: Vec::new(),
            session,
            stall_id: 0,
            stand: glam::Vec3::ZERO,
            second,
            sent: Default::default(),
            dir,
            content,
            players,
            saves,
            _tmp: tmp,
        };
        g.join("ada");
        let ada = g.body("ada");
        g.stand = support::position(&mut g.server, ada);
        let stall = spawn(
            &mut g.server,
            "patina-auction:stall",
            g.stand + glam::Vec3::new(2.0, 0.0, 0.0),
        );
        g.step(2);
        g.stall_id = support::durable(&mut g.server, stall);
        g.join("bo");
        g.join("cy");
        g
    }

    fn step(&mut self, ticks: u32) {
        let mut cs: Vec<&mut Client> = self.clients.iter_mut().map(|(_, c)| c).collect();
        self.server.step_with(&mut cs, ticks).unwrap();
    }

    fn client(&self, name: &str) -> &Client {
        &self
            .clients
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("{name} is here"))
            .1
    }

    /// How often `name` has been told `text`, words with no value in them.
    fn told(&self, name: &str, text: &str) -> usize {
        self.client(name)
            .messages()
            .iter()
            .filter(|m| support::is_text(&m.text, text))
            .count()
    }

    /// How often `name` has been told the text of `pieces` (words, and each value by
    /// its catalog name, `$name`): which message it is, since the harness records no
    /// message's arguments (screens-text-1 ask E7).
    fn told_like(&self, name: &str, pieces: &[&str]) -> usize {
        self.client(name)
            .messages()
            .iter()
            .filter(|m| support::is_template(&m.text, pieces))
            .count()
    }

    fn body_now(&mut self, name: &'static str) -> Option<u64> {
        let peer = self
            .server
            .with_world(move |world| {
                world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.name == name)
                    .map(|e| e.player_id)
            })
            .unwrap()?;
        body_of(&mut self.server, peer)
    }

    fn body(&mut self, name: &'static str) -> u64 {
        self.body_now(name)
            .unwrap_or_else(|| panic!("{name} has a body"))
    }

    fn stall(&mut self) -> u64 {
        let id = self.stall_id;
        self.server
            .with_world(move |world| {
                manifold_engine::entity_identity::resolve(world, id).map(|e| e.to_bits())
            })
            .unwrap()
            .expect("the stall is there")
    }

    /// `name` joins and stands by the stall.
    fn join(&mut self, name: &'static str) {
        let c = self.server.join(name).expect("the player joins");
        self.clients.push((name, c));
        for _ in 0..400 {
            if self.body_now(name).is_some() {
                break;
            }
            self.step(1);
        }
        self.step(5);
        if self.stall_id != 0 {
            let i = PLAYERS.iter().position(|n| *n == name).unwrap_or(3) as f32;
            let body = self.body(name);
            support::place(
                &mut self.server,
                body,
                self.stand + glam::Vec3::new(0.0, 0.0, i),
            );
        }
        self.step(3);
    }

    /// `name` quits.
    fn leave(&mut self, name: &str) {
        let i = self
            .clients
            .iter()
            .position(|(n, _)| *n == name)
            .expect("here");
        let (_, c) = self.clients.remove(i);
        c.leave();
        self.step(10);
    }

    /// The server saves, stops and starts again, and every player joins again, in
    /// the order they first did: a test client's identity is the order it joins a
    /// server in, so each is who they were. (A player who quits can come back only
    /// this way.)
    fn restart(self) -> Game {
        let Game {
            server,
            clients,
            session,
            stall_id,
            stand,
            second,
            dir,
            content,
            players,
            saves,
            _tmp,
            ..
        } = self;
        for (_, c) in clients {
            c.leave();
        }
        server.shutdown().unwrap();
        let server = serve(&dir, &content, &players, &saves);
        let mut g = Game {
            server,
            clients: Vec::new(),
            session,
            stall_id,
            stand,
            second,
            sent: Default::default(),
            dir,
            content,
            players,
            saves,
            _tmp,
        };
        for n in PLAYERS {
            g.join(n);
        }
        g
    }

    /// `name` sends `component`'s request `req` with `bytes`, at most five of a
    /// kind a second.
    fn send(
        &mut self,
        name: &'static str,
        component: &'static str,
        req: &'static str,
        bytes: Vec<u8>,
    ) {
        let n = self.sent.entry((name, req)).or_default();
        if *n == 5 {
            let second = self.second;
            self.step(second);
            self.sent.clear();
        }
        *self.sent.entry((name, req)).or_default() += 1;
        let (body, stall) = (self.body(name), self.stall());
        submit(&mut self.server, body, stall, component, req, bytes).expect("the request is taken");
    }

    /// [`Game::send`] with ints, then a few ticks for it to run.
    fn ask(
        &mut self,
        name: &'static str,
        component: &'static str,
        req: &'static str,
        values: &[i64],
    ) {
        self.send(name, component, req, ints(values));
        self.step(4);
    }

    fn holds(&mut self, name: &'static str, kind: &'static str) -> u64 {
        let body = self.body(name);
        holds(&mut self.server, body, kind)
    }

    fn balance(&mut self, name: &'static str) -> u64 {
        let body = self.body(name);
        balance(&mut self.server, body)
    }

    /// The house's listings, as the stall's public part holds them: its first
    /// field's length.
    fn listings(&mut self) -> u64 {
        let stall = self.stall();
        support::part_or_none(
            &mut self.server,
            stall,
            "patina-auction:auction_house--public",
        )
        .map_or(0, |b| support::varint(&b, &mut 0))
    }

    /// The public part's bytes: the listings as the engine keeps them.
    fn listings_part(&mut self) -> Vec<u8> {
        let stall = self.stall();
        support::part(
            &mut self.server,
            stall,
            "patina-auction:auction_house--public",
        )
    }

    /// `name` lists `count` of `kind` from their bag's first slot at `price`.
    fn sell(&mut self, name: &'static str, kind: &'static str, count: u32, price: i64) {
        give(&mut self.server, name, kind, count);
        self.step(2);
        self.ask(name, HOUSE, "sell", &[0, price]);
    }

    /// `name` gets `n` coins from the faucet.
    fn coins(&mut self, name: &'static str, n: i64) {
        self.ask(name, FAUCET, "coins", &[n]);
    }

    fn problems(&mut self) -> Vec<String> {
        support::problems(&mut self.server)
            .iter()
            .map(|p| p.notice())
            .collect()
    }

    /// Step until the house's timer and the mail after it have run: a minute and
    /// eleven seconds.
    fn a_minute(&mut self) {
        let second = self.second;
        self.step(second * 71);
    }
}

/// "Listed {name} for {price} coins.", the house's message for a listing: the
/// item's name and its price are its arguments.
const LISTED: [&str; 5] = ["Listed ", "$name", " for ", "$price", " coins."];
/// "You bought {kind.name}.".
const BOUGHT: [&str; 3] = ["You bought ", "$kind_name", "."];

#[test]
fn a_player_lists_an_item() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    assert_eq!(
        g.told_like("ada", &LISTED),
        1,
        "{:#?}",
        g.client("ada").messages()
    );
    assert_eq!(g.holds("ada", APPLE), 0, "the slot is empty");
    assert_eq!(g.listings(), 1);
    assert_eq!(
        in_cells(&mut g.server, APPLE),
        5,
        "the listing's cell holds the stack"
    );
    // A request whose values are not the handler's runs nothing.
    give(&mut g.server, "ada", APPLE, 2);
    g.step(2);
    g.send("ada", HOUSE, "sell", vec![198, 1, 7]);
    g.step(4);
    assert_eq!(g.holds("ada", APPLE), 2);
    assert_eq!(g.listings(), 1);
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_tampered_sell_changes_nothing() {
    let mut g = Game::boot();
    // Ten listings, each a pebble from the first slot.
    for _ in 0..10 {
        g.sell("ada", PEBBLE, 1, 5);
    }
    assert_eq!(g.listings(), 10);
    give(&mut g.server, "ada", APPLE, 3);
    g.step(2);
    // A price of 0.
    g.ask("ada", HOUSE, "sell", &[0, 0]);
    // Values of the wrong kind: a float's bytes where an int goes, and too few.
    g.send("ada", HOUSE, "sell", vec![0, 0, 0, 0, 0, 0, 0xf0, 0x3f, 9]);
    g.send("ada", HOUSE, "sell", ints(&[0]));
    g.step(4);
    assert_eq!(g.holds("ada", APPLE), 3, "the bag is as it was");
    assert_eq!(g.listings(), 10, "the map is as it was");
    // An eleventh.
    g.ask("ada", HOUSE, "sell", &[0, 5]);
    assert_eq!(
        g.told_like(
            "ada",
            &["You already have ", "$max_per_seller", " listings."]
        ),
        1,
        "{:#?}",
        g.client("ada").messages()
    );
    assert_eq!(
        g.holds("ada", APPLE),
        3,
        "the eleventh's items stay in the bag"
    );
    assert_eq!(g.listings(), 10);
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_buyer_buys() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    g.coins("bo", 100);
    assert_eq!(g.balance("bo"), 100);
    g.ask("bo", HOUSE, "buy", &[1]);
    assert_eq!(
        g.told_like("bo", &BOUGHT),
        1,
        "{:#?}",
        g.client("bo").messages()
    );
    assert_eq!(g.holds("bo", APPLE), 5, "the apples are in his bag");
    assert_eq!(g.balance("bo"), 70);
    assert_eq!(g.balance("ada"), 28, "paid at once, less the fee");
    assert_eq!(g.listings(), 0, "the listing is gone");
    assert_eq!(in_cells(&mut g.server, APPLE), 0, "and its cell");
    // The fee's 2 coins are burned: 100 paid in, 70 and 28 left. (An amount's burn
    // goes to the engine's amount flows and its ledger's aggregates, written later;
    // a test sees its reason only if the ledger has it yet.)
    assert_eq!(g.balance("bo") + g.balance("ada"), 98, "2 burned");
    let (unwritten, count) = burns(&mut g.server);
    eprintln!("a_buyer_buys: the ledger's burns: {count}; not yet written: {unwritten:#?}");
    assert!(
        unwritten.is_empty() || unwritten.iter().any(|b| b.contains("auction fee")),
        "as the auction's: {unwritten:#?}"
    );
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn each_failed_purchase_says_why_and_changes_nothing() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    let unchanged = |g: &mut Game, bo_coins: u64, bo_pebbles: u64| {
        assert_eq!(g.listings(), 1);
        assert_eq!(in_cells(&mut g.server, APPLE), 5);
        assert_eq!(g.holds("bo", APPLE), 0);
        assert_eq!(g.holds("bo", PEBBLE), bo_pebbles);
        assert_eq!(g.balance("bo"), bo_coins);
        assert_eq!(g.balance("ada"), 0);
    };
    // `.gone`
    g.ask("bo", HOUSE, "buy", &[99]);
    assert_eq!(g.told("bo", "Someone else got there first."), 1);
    unchanged(&mut g, 0, 0);
    // `.own_listing`
    g.ask("ada", HOUSE, "buy", &[1]);
    assert_eq!(g.told("ada", "That's your own listing."), 1);
    unchanged(&mut g, 0, 0);
    // `.too_poor(need)`
    g.ask("bo", HOUSE, "buy", &[1]);
    assert_eq!(g.told_like("bo", &["That costs ", "$need", " coins."]), 1);
    unchanged(&mut g, 0, 0);
    // `.bag_full`: six slots of pebbles.
    g.coins("bo", 100);
    give(&mut g.server, "bo", PEBBLE, 6 * 64);
    g.step(3);
    assert_eq!(g.holds("bo", PEBBLE), 6 * 64);
    g.ask("bo", HOUSE, "buy", &[1]);
    assert_eq!(
        g.told("bo", "Make room in your bag first."),
        1,
        "{:#?}",
        g.client("bo").messages()
    );
    unchanged(&mut g, 100, 6 * 64);
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn two_buyers_on_one_tick() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    g.coins("bo", 100);
    g.coins("cy", 100);
    // Both before a tick runs either.
    g.send("bo", HOUSE, "buy", ints(&[1]));
    g.send("cy", HOUSE, "buy", ints(&[1]));
    g.step(4);
    let first = "Someone else got there first.";
    let (bo, cy) = (
        (g.told_like("bo", &BOUGHT), g.told("bo", first)),
        (g.told_like("cy", &BOUGHT), g.told("cy", first)),
    );
    assert!(
        (bo, cy) == ((1, 0), (0, 1)) || (bo, cy) == ((0, 1), (1, 0)),
        "one buys, the other is told: bo {bo:?}, cy {cy:?}"
    );
    let (b, c) = (g.holds("bo", APPLE), g.holds("cy", APPLE));
    assert_eq!(b + c, 5, "the apples are in one bag");
    assert_eq!(g.balance("bo") + g.balance("cy"), 170, "one paid");
    assert_eq!(g.balance("ada"), 28);
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_listing_expires_and_goes_home() {
    let mut g = Game::boot();
    // Ada is here: the mail gives the pebbles back at once.
    g.sell("ada", PEBBLE, 3, 9);
    assert_eq!(g.holds("ada", PEBBLE), 0);
    a_day_later(&mut g.server);
    g.a_minute();
    assert_eq!(g.listings(), 0, "the timer took it out");
    assert_eq!(g.holds("ada", PEBBLE), 3, "the pebbles came back");
    // Bo is away: they wait in the mail, through a restart, until he comes back.
    g.sell("bo", APPLE, 4, 9);
    assert_eq!(g.holds("bo", APPLE), 0);
    g.leave("bo");
    a_day_later(&mut g.server);
    g.a_minute();
    assert_eq!(g.listings(), 0, "the timer took it out");
    assert_eq!(
        in_cells(&mut g.server, APPLE),
        4,
        "the apples wait in the mail"
    );
    let mut g = g.restart();
    let second = g.second;
    g.step(second * 6);
    assert_eq!(g.holds("bo", APPLE), 4, "he has them on coming back");
    assert_eq!(in_cells(&mut g.server, APPLE), 0);
    // Cy is here and her bag is full: the mail's `give` is refused at the call
    // (`BagFull`, E2), and the apples wait in the mail.
    g.sell("cy", APPLE, 2, 9);
    give(&mut g.server, "cy", PEBBLE, 6 * 64);
    g.step(2);
    assert_eq!(g.holds("cy", PEBBLE), 6 * 64);
    a_day_later(&mut g.server);
    g.a_minute();
    assert_eq!(g.listings(), 0, "the timer took it out");
    assert_eq!(g.holds("cy", APPLE), 0, "no room in her bag");
    assert_eq!(
        in_cells(&mut g.server, APPLE),
        2,
        "the apples wait in the mail"
    );
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn an_offline_seller_is_paid_when_they_come_back() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    g.leave("ada");
    g.coins("bo", 100);
    g.ask("bo", HOUSE, "buy", &[1]);
    assert_eq!(
        g.told_like("bo", &BOUGHT),
        1,
        "{:#?}",
        g.client("bo").messages()
    );
    assert_eq!(g.balance("bo"), 70);
    // Saved, stopped, started again; Ada comes back with the others.
    let mut g = g.restart();
    assert_eq!(g.balance("bo"), 70, "kept through the restart");
    let second = g.second;
    g.step(second * 6);
    assert_eq!(g.balance("ada"), 28, "the coins waited for her");
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_restart_keeps_the_house() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    g.sell("ada", PEBBLE, 3, 9);
    let part = g.listings_part();
    let (apples, pebbles) = (
        in_cells(&mut g.server, APPLE),
        in_cells(&mut g.server, PEBBLE),
    );
    assert_eq!((apples, pebbles), (5, 3));
    let mut g = g.restart();
    assert_eq!(g.listings_part(), part, "the listings as they were");
    assert_eq!(in_cells(&mut g.server, APPLE), 5);
    assert_eq!(in_cells(&mut g.server, PEBBLE), 3);
    g.coins("bo", 100);
    g.ask("bo", HOUSE, "buy", &[2]);
    assert_eq!(g.holds("bo", PEBBLE), 3, "listing 2 is the pebbles");
    // `next_id` was kept: the next listing is 3.
    g.sell("ada", PEBBLE, 2, 9);
    g.ask("bo", HOUSE, "buy", &[3]);
    assert_eq!(g.holds("bo", PEBBLE), 5);
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_live_edit_keeps_the_listings() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 5, 30);
    g.sell("ada", PEBBLE, 3, 9);
    let house = g.session.file("auction_house.pta");
    let edited = house
        .replace("You bought {kind.name}.", "Bought {kind.name}.")
        .replace(
            "    ends_at: Moment\n",
            "    ends_at: Moment\n    note: int\n",
        )
        .replace(
            "ends_at: now() + listing_time,\n",
            "ends_at: now() + listing_time,\n            note: 0,\n",
        );
    assert_ne!(edited, house);
    g.session
        .save("auction_house.pta", &edited)
        .expect("the edit compiles");
    {
        let mut cs: Vec<&mut Client> = g.clients.iter_mut().map(|(_, c)| c).collect();
        reload::reloaded_with(&mut g.server, &mut cs, MOD_ID);
    }
    assert_eq!(g.listings(), 2, "every listing kept");
    assert_eq!(in_cells(&mut g.server, APPLE), 5);
    g.coins("bo", 100);
    g.ask("bo", HOUSE, "buy", &[1]);
    assert_eq!(
        g.told_like("bo", &["Bought ", "$kind_name", "."]),
        1,
        "{:#?}",
        g.client("bo").messages()
    );
    assert_eq!(g.holds("bo", APPLE), 5, "its item with it");
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// Each item kind in the players' bags and in every cell, and the coins in their
/// purses with those burned, against what was given and minted.
fn check(g: &mut Game, apples: u64, pebbles: u64, faucet: u64, burned: u64, when: &str) {
    let here: Vec<&'static str> = PLAYERS
        .iter()
        .copied()
        .filter(|n| g.clients.iter().any(|(c, _)| c == n))
        .collect();
    let (mut a, mut p) = (0, 0);
    let mut mirrors = Vec::new();
    for n in here {
        a += g.holds(n, APPLE);
        p += g.holds(n, PEBBLE);
        mirrors.push((n, g.balance(n)));
    }
    a += in_cells(&mut g.server, APPLE) as u64;
    p += in_cells(&mut g.server, PEBBLE) as u64;
    assert_eq!((a, p), (apples, pebbles), "items, {when}");
    // The coins where they are: the purses' cells and the mail's.
    let coins = coins_in_cells(&mut g.server);
    assert_eq!(
        coins + burned,
        faucet,
        "coins, {when}: in cells {coins}; the purses' mirrors {mirrors:?}"
    );
}

/// How many coins every loaded entity's cells hold.
fn coins_in_cells(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            manifold_server_state::items::cells::cell_totals(world)
                // base-items' coins (ladder-on-base).
                .get("amount base:coins")
                .copied()
                .unwrap_or(0)
        })
        .unwrap() as u64
}

#[test]
fn nothing_is_made_or_lost() {
    let mut g = Game::boot();
    let mut faucet = 0u64;
    let mut burned = 0u64;
    g.sell("ada", APPLE, 5, 30);
    g.sell("ada", PEBBLE, 3, 9);
    g.sell("cy", APPLE, 2, 500);
    // Cy's bag: all but three pebbles' room full, so her apples have none to come
    // back to.
    give(&mut g.server, "cy", PEBBLE, 6 * 64 - 3);
    g.step(2);
    check(&mut g, 7, 6 * 64, faucet, burned, "after three sells");
    g.coins("bo", 100);
    g.coins("cy", 50);
    faucet += 150;
    g.ask("bo", HOUSE, "buy", &[1]); // 30: 2 burned
    burned += 2;
    g.ask("cy", HOUSE, "buy", &[2]); // 9: none burned; the pebbles fill her bag
    assert_eq!(g.holds("bo", APPLE), 5);
    assert_eq!(g.holds("cy", PEBBLE), 6 * 64);
    check(&mut g, 7, 6 * 64, faucet, burned, "after two buys");
    g.ask("bo", HOUSE, "buy", &[99]); // gone
    g.ask("cy", HOUSE, "buy", &[3]); // her own
    g.ask("ada", HOUSE, "buy", &[3]); // too poor: 37 coins of 500
    check(&mut g, 7, 6 * 64, faucet, burned, "after three that failed");
    a_day_later(&mut g.server);
    g.a_minute();
    assert_eq!(g.listings(), 0);
    assert_eq!(
        in_cells(&mut g.server, APPLE),
        2,
        "Cy's apples wait in the mail: her bag is full"
    );
    check(&mut g, 7, 6 * 64, faucet, burned, "after the rest expired");
    let problems = g.problems();
    assert!(problems.is_empty(), "{problems:#?}");
}

/// Two purchases in one tick into a bag with room for one: the engine checks a
/// run's item ops at the call, against what the tick's runs before it put in the
/// bag (E2), so the second's `has_room_for` says no. It is told "Make room in your
/// bag first." and nothing of it happens: its listing, its cell and the buyer's
/// coins stay.
#[test]
fn a_place_that_does_not_fit_after_its_check() {
    let mut g = Game::boot();
    g.sell("ada", APPLE, 16, 10);
    g.sell("ada", APPLE, 16, 10);
    g.coins("bo", 100);
    // Five slots full of pebbles: room for one stack of apples.
    give(&mut g.server, "bo", PEBBLE, 5 * 64);
    g.step(2);
    g.send("bo", HOUSE, "buy", ints(&[1]));
    g.send("bo", HOUSE, "buy", ints(&[2]));
    g.step(4);
    let bought = g.told_like("bo", &BOUGHT);
    let full = g.told("bo", "Make room in your bag first.");
    let (apples, cells, listings) = (
        g.holds("bo", APPLE),
        in_cells(&mut g.server, APPLE),
        g.listings(),
    );
    let (bo, ada) = (g.balance("bo"), g.balance("ada"));
    let problems = g.problems();
    assert_eq!((bought, full), (1, 1), "{:#?}", g.client("bo").messages());
    assert_eq!(apples, 16, "one stack in the bag");
    assert_eq!(
        (cells, listings),
        (16, 1),
        "the other's listing and cell stay"
    );
    assert_eq!(bo, 90, "paid once");
    assert_eq!(
        ada, 9,
        "the seller paid once, less the fee (5% of 10, a half, rounds up)"
    );
    assert!(problems.is_empty(), "{problems:#?}");
}

// ---- stage 9: under load ----

/// The engine's cost ledger for the mod: each label, its runs, their fuel, and the
/// fuel of its heaviest tick. A rolling window of ticks.
type Ledger = Vec<(String, u64, u64, u64)>;

fn ledger(server: &mut Server) -> Ledger {
    ledger_of(server, MOD_ID)
}

/// [`ledger`] for the mod `module`: the mail is base-items' (ladder-on-base), so its
/// runs are charged to base-items.
fn ledger_of(server: &mut Server, module: &'static str) -> Ledger {
    server
        .with_world(move |world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .labels(Some(module))
                .iter()
                .map(|r| {
                    (
                        r.name.to_string(),
                        r.stats.calls,
                        r.stats.fuel,
                        r.stats.fuel_max,
                    )
                })
                .collect()
        })
        .unwrap()
}

fn cost_window(server: &mut Server) -> u32 {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptCosts>()
                .window()
        })
        .unwrap()
}

/// The ledger's row of the label holding `what`.
fn row(l: &Ledger, what: &str) -> Option<(u64, u64, u64)> {
    l.iter()
        .find(|r| r.0.contains(what))
        .map(|r| (r.1, r.2, r.3))
}

impl Game {
    /// Let the cost window go by, so what runs next has it to itself.
    fn quiet(&mut self) {
        let w = cost_window(&mut self.server) + 1;
        self.step(w);
        self.sent.clear();
    }

    /// One `name` run of the house's request `req`, alone in the cost window:
    /// its fuel, the fuel of each other label that ran with it, and the wall time
    /// of the tick it ran in.
    fn measure(
        &mut self,
        name: &'static str,
        req: &'static str,
        values: &[i64],
    ) -> (u64, Ledger, u128) {
        self.quiet();
        self.send(name, HOUSE, req, ints(values));
        let label = format!("AuctionHouse.request {req}");
        for _ in 0..4 {
            let t = std::time::Instant::now();
            self.step(1);
            let us = t.elapsed().as_micros();
            let l = ledger(&mut self.server);
            if let Some((calls, fuel, _)) = row(&l, &label) {
                assert_eq!(calls, 1, "`{label}` ran once");
                return (fuel, l, us);
            }
        }
        panic!("`{label}` did not run");
    }

    /// Step until a run of the label holding `what` has the window to itself:
    /// its fuel, at most `seconds` on.
    fn next_run(&mut self, what: &str, seconds: u32) -> Option<u64> {
        self.next_run_in(MOD_ID, what, seconds)
    }

    /// [`Self::next_run`], for a label of the mod `module`.
    fn next_run_in(&mut self, module: &'static str, what: &str, seconds: u32) -> Option<u64> {
        self.quiet();
        for _ in 0..(seconds * self.second / 10) {
            self.step(10);
            if let Some((calls, fuel, _)) = row(&ledger_of(&mut self.server, module), what)
                && calls > 0
            {
                return Some(fuel / calls);
            }
        }
        None
    }
}

impl Game {
    /// Every listing's time is up: step until the house's timer has taken them out
    /// and the mail has given them back. The fuel of the timer's heaviest run and
    /// of the mail's, while it is in the cost window.
    fn expiry(&mut self) -> (Option<u64>, Option<u64>) {
        let second = self.second;
        let mut timer = None;
        for _ in 0..(70 * second / 10) {
            self.step(10);
            if self.listings() == 0 {
                timer = row(&ledger(&mut self.server), "every 1min").map(|r| r.2);
                break;
            }
        }
        let mut mail = None;
        for _ in 0..(10 * second / 10) {
            self.step(10);
            if in_cells(&mut self.server, APPLE) == 0 {
                mail =
                    row(&ledger_of(&mut self.server, "base-items"), "Mail.every 5s").map(|r| r.2);
                break;
            }
        }
        (timer, mail)
    }
}

/// What was measured end to end on engine `0725a3d95` (2026-11-15), by the engine's
/// cost ledger, each run alone in its window, at dev: a run, the listings it ran
/// with, its fuel (about 2% less at release). Each is held to these with a tenth of
/// slack (the orchestrator's rule, as rungs 8 and 9 hold theirs).
///
/// (Before a map's part was left alone by a run that did not write it, written back
/// from its first changed row, and read with the straight-line reader: a sell
/// 24,834, 215,756 and 538,611; a buy 28,065, 211,557 and 521,962; the timer with
/// none due 37,491, 365,745 and 920,231; the mail, empty, 1,432; every one due at
/// once 51,813,009, and the mail giving them back 547,775.)
/// Re-set by perf-opt-1 (2026-11-19, engine `d3bc73a70b`, release, pinned): each the
/// lower of its pin and that run's measure, so no gate rose (the compiler's
/// optimiser, integer checks, map index and inlining).
const PINNED: &[(&str, u64, u64)] = &[
    ("a sell", 10, 11_466),
    ("a buy", 10, 13_628),
    ("the timer, none due", 10, 8_076),
    ("the mail, empty", 10, 753),
    ("a sell", 100, 79_624),
    ("a buy", 100, 78_247),
    ("the timer, none due", 100, 71_394),
    ("a sell", 250, 194_564),
    ("a buy", 250, 187_337),
    ("the timer, none due", 250, 178_361),
    ("the timer, every one due", 256, 18_546_295),
    ("the mail, giving 256 back", 256, 403_251),
];

/// Hold a run's fuel to what was pinned for it.
fn held_to_its_pin(what: &str, at: u64, fuel: Option<u64>) {
    let Some(fuel) = fuel else {
        panic!("{what} with {at} listings did not run");
    };
    if let Some((.., pinned)) = PINNED.iter().find(|(w, n, _)| *w == what && *n == at) {
        assert!(
            fuel * 10 <= pinned * 11,
            "{what} with {at} listings: {fuel} fuel is over the {pinned} pinned by more than a tenth"
        );
    }
}

/// Rung 10 under load, for the report (`docs/slice-10-report.md`, section 7): one
/// seller lists until the stall holds 256 listings, the most cells the engine lets
/// an entity hold. On the way, the fuel of a sell, a buy, the house's timer and the
/// mail at 10, 100 and 250 listings; at 256 every listing's time is up at once.
/// Then 256 again, and one more. The example's `max_per_seller` is raised to 1,000
/// here so that one seller can, and her bag has room for what comes back. Fuel is
/// the same in either profile; times mean something only at release.
#[test]
#[ignore = "release gate: run by e2e/manifold/release-gates.sh"]
fn the_house_under_load_and_its_257th_listing() {
    let mut g = Game::boot_custom(
        |s| s.replace("let max_per_seller = 10", "let max_per_seller = 1000"),
        Some(32),
    );
    eprintln!(
        "== rung 10: the auction house under load ({}) ==",
        profile()
    );
    g.coins("bo", 1000);
    assert_eq!(g.balance("bo"), 1000);
    let mut held = 0u64;
    let mut next_id = 1i64;
    for at in [10u64, 100, 250] {
        while held < at {
            g.sell("ada", APPLE, 1, 40);
            held += 1;
            next_id += 1;
        }
        assert_eq!(g.listings(), held, "{held} listed");
        // A sell with `at` listings, a buy with `at + 1`.
        give(&mut g.server, "ada", APPLE, 1);
        let (sell, _, sell_us) = g.measure("ada", "sell", &[0, 40]);
        let (buy, with, buy_us) = g.measure("bo", "buy", &[next_id]);
        next_id += 1;
        assert_eq!(g.listings(), held, "bought one");
        let timer = g.next_run("every 1min", 70);
        // The mail is base-items' (ladder-on-base): its runs are in base-items' ledger.
        let mail = g.next_run_in("base-items", "Mail.every 5s", 10);
        eprintln!(
            "at {at} listings: a sell {sell} fuel (its tick {sell_us} us); a buy {buy} fuel (its tick {buy_us} us; with it {with:?}); the timer, none due, {timer:?}; the mail, empty, {mail:?}"
        );
        held_to_its_pin("a sell", at, Some(sell));
        held_to_its_pin("a buy", at, Some(buy));
        held_to_its_pin("the timer, none due", at, timer);
        held_to_its_pin("the mail, empty", at, mail);
    }
    assert_eq!(g.balance("bo"), 1000 - 3 * 40, "three bought");
    assert_eq!(g.holds("bo", APPLE), 3);

    // 256, the most cells an entity holds; every listing's time up at once.
    while held < 256 {
        g.sell("ada", APPLE, 1, 40);
        held += 1;
    }
    assert_eq!(g.listings(), 256);
    let before = g.holds("ada", APPLE);
    a_day_later(&mut g.server);
    let t = std::time::Instant::now();
    let (timer, mail) = g.expiry();
    let took = t.elapsed();
    held_to_its_pin("the timer, every one due", 256, timer);
    held_to_its_pin("the mail, giving 256 back", 256, mail);
    let problems = g.problems();
    eprintln!(
        "256 listings' time up at once: the timer {timer:?} fuel, the mail {mail:?} fuel ({took:?} of wall time for both, ticks between); listings {}; ada's bag {} apples (had {before}); the cells {}; problems {problems:#?}",
        g.listings(),
        g.holds("ada", APPLE),
        in_cells(&mut g.server, APPLE),
    );
    assert!(problems.is_empty(), "{problems:#?}");

    // 256 again, then the 257th.
    while g.listings() < 256 {
        g.sell("ada", APPLE, 1, 40);
    }
    let bag = g.holds("ada", APPLE);
    let cells = in_cells(&mut g.server, APPLE);
    let told_before = g.client("ada").messages().len();
    g.sell("ada", APPLE, 1, 40);
    let told: Vec<String> = g.client("ada").messages()[told_before..]
        .iter()
        .map(|m| m.text.clone())
        .collect();
    let problems = g.problems();
    let (bag_now, cells_now, listings) = (
        g.holds("ada", APPLE),
        in_cells(&mut g.server, APPLE),
        g.listings(),
    );
    eprintln!(
        "the 257th listing: ada told {told:?}; her bag {bag_now} apples (had {bag} and was given 1); the cells {cells_now} (had {cells}); listings {listings}; problems {problems:#?}"
    );
    // The engine refuses the 257th cell at the call (E2): the run fails at the
    // line, saying so, and nothing of it happens.
    assert!(told.is_empty(), "the seller is told nothing: {told:?}");
    assert_eq!(listings, 256);
    assert_eq!(
        (bag_now, cells_now),
        (bag + 1, cells),
        "her apple stays with her"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("the entity holds as many cells as it may")),
        "{problems:#?}"
    );
    // And the house's timer goes on after it.
    a_day_later(&mut g.server);
    g.a_minute();
    eprintln!(
        "a day after the 257th: listings {}; the cells {}",
        g.listings(),
        in_cells(&mut g.server, APPLE),
    );
    assert_eq!(g.listings(), 0, "every listing expired");
}
