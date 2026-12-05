//! Decided rules of items only a running engine shows (decision-proofs, unit
//! r7/proofs-4, fork E), on the test mod `tests/mods/patina-r7-proofs-4-e`: each
//! player's body carries its `Picker` and a container of one of its layouts (`open`,
//! which lets the mod in, with a ring slot; `sealed`, its owner's alone).
//!
//! - `a_ring_is_active_only_in_the_slot_its_data_lists`: the ring's kind lists the
//!   mod's ring slot (`manifold:equippable`), a slot the mod declares in data
//!   (`data/equipment_slots/`) and the bag's layout places: in the bag it is inert; put
//!   in the ring slot it hears `on equipped` with `.equipment("…:ring")`; moved back
//!   into the bag it hears `on unequipped` on its stack where it is now (Q46).
//! - `a_second_mod_offering_a_trait_on_one_kind_is_refused_at_load`: a second mod
//!   offers the lamp mod's `Glowing` on its own item, and its data lists that item on
//!   the lamp's kind: the kind's stacks would have two callees for `glow`, so the
//!   engine refuses the later mod when the mods load, saying so, and the lamp's mod
//!   carries on.
//! - `a_bag_that_refuses_the_mod_fails_a_take_in_words`: with the `sealed` bag, the
//!   picker's take fails the run, in words naming the bag's access list; with the
//!   `open` bag, the take and the give work.
//! - `a_bag_that_refuses_the_mod_fails_a_give_in_words`: with the `sealed` bag, the
//!   picker's give fails the run, in words naming the bag's access list, not as a full
//!   bag (`BagFull`); the bag is as it was.
//! - `an_items_name_goes_out_as_its_kind_for_each_reader`: the picker tells its
//!   player a gem's `name` (`text`): it arrives as the engine's plain text with the
//!   gem's kind as its `Item` argument, which each reader's machine names from the
//!   mod's catalogs (`locales/en`, `locales/fr`).
//! - `an_items_name_reads_in_each_readers_language`: that text, formatted as a
//!   reader's machine formats it (`manifold-l10n`'s `Localizer`) with the mod's
//!   catalogs, reads "Gem" to an English reader and "Gemme" to a French one.

mod support;

use std::path::PathBuf;

use manifold_ecs::Entity;
use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, write};

const MOD: &str = "patina-r7-proofs-4-e";
const PACK: &str = "patina-r7-e-players";
const RING: &str = "patina-r7-proofs-4-e:ring";
const GEM: &str = "patina-r7-proofs-4-e:gem";
const GLOW2: &str = "patina-r7-e-glow2";

struct Rig {
    server: Server,
    player: Client,
    peer: u64,
    body: u64,
    _session: Session,
    _tmp: tempfile::TempDir,
}

/// The mod built (and `more` mods beside it, each built against it), the players'
/// pack with a bag of layout `layout`, the session served and ada joined.
fn rig_with(layout: &str, more: &[(&str, &[(&str, &str)])]) -> Rig {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let mut others: Vec<PathBuf> = Vec::new();
    for (id, files) in more {
        let other = tmp.path().join(id);
        for (rel, text) in *files {
            write(&other, rel, text);
        }
        Session::open(&other, std::slice::from_ref(&dir))
            .build()
            .unwrap_or_else(|e| panic!("{id} compiles: {e:#?}"));
        others.push(other);
    }
    let pack = tmp.path().join(PACK);
    let container = format!("\"manifold-item:container\": (layout: \"{MOD}:{layout}\")");
    player_pack(
        &pack,
        PACK,
        &[
            &format!("{MOD}:picker"),
            &format!("{MOD}:picker--public"),
            &container,
        ],
        true,
    );
    let mut test = ModTest::at(&dir);
    for o in &others {
        test = test.with_dev_mod(o);
    }
    let booted = test.with_dev_mod(&pack).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut player = server.join("ada").expect("ada joins");
    let peer = player.player_id().expect("accepted");
    let mut body = None;
    for _ in 0..400 {
        body = support::body_of(&mut server, peer);
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut player], 1).unwrap();
    }
    let body = body.expect("a body");
    server.step_with(&mut [&mut player], 10).unwrap();
    Rig {
        server,
        player,
        peer,
        body,
        _session: session,
        _tmp: tmp,
    }
}

fn rig(layout: &str) -> Rig {
    rig_with(layout, &[])
}

impl Rig {
    fn ticks(&mut self, n: u32) {
        self.server.step_with(&mut [&mut self.player], n).unwrap();
    }

    /// Give ada `count` of `kind`, by the engine's probe.
    fn give(&mut self, kind: &'static str, count: u32) {
        self.server
            .with_world(move |world| {
                manifold_server_state::items::probe::give(world, "ada", kind, count)
            })
            .unwrap()
            .unwrap_or_else(|e| panic!("{kind} for ada: {e}"));
        self.ticks(10);
    }

    /// The stacks of `kind` in ada's container: (section, slot, count, the ints of
    /// its `--public` part, empty when it has none).
    fn stacks(&mut self, kind: &'static str) -> Vec<(usize, u32, u32, Vec<i64>)> {
        let body = self.body;
        self.server
            .with_world(move |world| {
                let e = Entity::from_bits(body).expect("an entity").0;
                let hecs = world.hecs_ref();
                let c = hecs
                    .get::<&manifold_item::container::HostContainer>(e)
                    .expect("a container");
                let public = format!("{kind}--public");
                let mut out = Vec::new();
                for (s, section) in c.0.sections.iter().enumerate() {
                    if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                        for (i, st) in slots {
                            if st.kind != kind {
                                continue;
                            }
                            let ints = st
                                .patch
                                .set
                                .iter()
                                .find(|(k, _, _)| *k == public)
                                .map_or(Vec::new(), |(_, _, v)| support::ints(v));
                            out.push((s, *i, st.count, ints));
                        }
                    }
                }
                out
            })
            .unwrap()
    }

    /// Move ada's stack in section `from.0`, slot `from.1` to section `to.0`, slot
    /// `to.1` of her container, by the server's own rule.
    fn move_within(&mut self, from: (usize, u32), to: (usize, u32)) {
        use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
        use manifold_item::ops::Count;
        use manifold_server_state::items::{ItemActor, ItemOrigin, ItemTxn, submit_item_txn};
        let body = self.body;
        self.server
            .with_world(move |world| {
                let id = manifold_engine::entity_identity::durable_id(
                    world,
                    Entity::from_bits(body).expect("an entity"),
                );
                let root = || ContainerRef::root(HostRef::Entity(id));
                submit_item_txn(
                    world,
                    ItemTxn {
                        actor: ItemActor::Rule(None),
                        ops: vec![ItemOp::Move {
                            from: SlotRef::index(root(), from.0 as _, from.1),
                            to: SlotRef::index(root(), to.0 as _, to.1),
                            count: Count::All,
                            guard: None,
                        }],
                        key: None,
                        space: manifold_world::WorldSpaceId::DEFAULT,
                        peer: None,
                        origin: ItemOrigin::System("r7 proofs e2e"),
                    },
                )
                .map(|_| ())
            })
            .unwrap()
            .expect("the move is submitted");
        self.ticks(10);
    }

    /// ada asks the picker's request `name` (no values), as the engine takes a
    /// client's request; then ten ticks.
    fn ask(&mut self, name: &str) {
        let (peer, body) = (self.peer, self.body);
        let key = format!("{MOD}:picker");
        let name = name.to_string();
        let uuid = self.uuid();
        self.server
            .with_world(move |world| {
                let subject = manifold_engine::entity_identity::durable_id(
                    world,
                    Entity::from_bits(body).unwrap(),
                );
                manifold_server_state::script_host::requests::submit(
                    world,
                    peer,
                    uuid,
                    subject,
                    &key,
                    &name,
                    Vec::new(),
                    false,
                )
                .map_err(|e| format!("{e:?}"))
            })
            .unwrap()
            .expect("the request is taken");
        self.ticks(10);
    }

    fn uuid(&mut self) -> [u8; 16] {
        let peer = self.peer;
        self.server
            .with_world(move |world| {
                world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.player_id == peer)
                    .map(|e| e.persistent_uuid.0)
            })
            .unwrap()
            .expect("connected")
    }

    /// The picker's synced ints on ada's body: took, gave.
    fn picker(&mut self) -> Vec<i64> {
        support::ints(&support::part(
            &mut self.server,
            self.body,
            &format!("{MOD}:picker--public"),
        ))
    }

    fn notices(&mut self) -> Vec<String> {
        support::notices(&mut self.server)
    }
}

/// [O6] An item is active in the equipment slots its kind lists, beyond the hands: a
/// ring slot the mod declares in data, placed by the bag's layout.
#[test]
fn a_ring_is_active_only_in_the_slot_its_data_lists() {
    let mut r = rig("open");
    r.give(RING, 1);
    let mut at = r.stacks(RING);
    assert_eq!(at.len(), 1, "one ring: {at:?}");
    if at[0].0 != 0 {
        // Given straight into its slot: back into the bag first.
        r.move_within((at[0].0, at[0].1), (0, 0));
        at = r.stacks(RING);
    }
    assert_eq!((at[0].0, at[0].1), (0, 0), "in the bag");
    let before = at[0].3.clone();
    let worn_before = before.first().copied().unwrap_or(0);
    let off_before = before.get(2).copied().unwrap_or(0);

    // In the bag it is inert: a few more ticks hear nothing.
    r.ticks(20);
    assert_eq!(r.stacks(RING)[0].3, before, "inert in the bag");

    // Into the ring slot: active there, hearing which slot.
    r.move_within((0, 0), (1, 0));
    let worn = r.stacks(RING);
    assert_eq!((worn[0].0, worn[0].1), (1, 0), "in the ring slot");
    assert_eq!(
        worn[0].3,
        vec![worn_before + 1, 1, off_before],
        "equipped once, in the mod's ring slot"
    );

    // Back into the bag: it stops being active, and its `on unequipped` runs on the
    // stack where it is now, not on the ring slot it left (Q46).
    r.move_within((1, 0), (0, 2));
    let off = r.stacks(RING);
    assert_eq!((off[0].0, off[0].1), (0, 2), "back in the bag");
    assert_eq!(
        off[0].3,
        vec![worn_before + 1, 0, off_before + 1],
        "unequipped once, on its stack in the bag"
    );
    let n = r.notices();
    assert!(n.is_empty(), "no script problems: {n:#?}");
    r.server.shutdown().unwrap();
}

/// [O6, the owner's D3] Two item components of one kind can't offer the same trait
/// function: the later mod is refused when the mods load.
#[test]
fn a_second_mod_offering_a_trait_on_one_kind_is_refused_at_load() {
    let manifest = format!(
        "[package]
id = \"{GLOW2}\"
name = \"{GLOW2}\"
display_name = \"{GLOW2}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"patina_r7_e_glow2.component.wasm\"
data_format = 1

[deps]
{MOD} = \"^0.1\"

[runtime]
memory = \"scratch\"
"
    );
    let shade = "// A shade offers the lamp mod's Glowing on its stacks, and its data puts it on
// the lamp's kind too: two item components of one kind offering one trait method.
item Shade: Carried, Glowing {
    sync var dim = 0

    fn glow(by: int) acts {
        dim += by
    }
}
";
    let kind = format!(
        "ItemKind(id: \"{GLOW2}:shade\", components: {{ \"manifold:identity\": Unique }})\n"
    );
    let patch = format!(
        "[ Patch(target: \"{MOD}:lamp\", ops: [\n        Set(path: [\"components\", \"{GLOW2}:shade\"], value: ()),\n]) ]\n"
    );
    let files: &[(&str, &str)] = &[
        ("mod.toml", &manifest),
        ("scripts/shade.pta", shade),
        ("data/items/shade.ron", &kind),
        ("data/items/on_lamp.update.ron", &patch),
    ];
    let mut r = rig_with("open", &[(GLOW2, files)]);
    let log: Vec<String> = r.server.log().into_iter().map(|l| l.message).collect();
    let clash = log.iter().find(|l| {
        l.contains(&format!("item kind `{MOD}:lamp`")) && l.contains("offer the same trait method")
    });
    assert!(clash.is_some(), "the clash is said: {log:#?}");
    let clash = clash.unwrap();
    assert!(
        clash.contains(&format!("{MOD}:lamp")) && clash.contains(&format!("{GLOW2}:shade")),
        "naming both components: {clash}"
    );
    assert!(
        log.iter()
            .any(|l| l.contains(&format!("mod '{GLOW2}' is disabled"))),
        "the later mod is refused: {log:#?}"
    );
    assert!(
        !log.iter()
            .any(|l| l.contains(&format!("mod '{MOD}' is disabled"))),
        "the lamp's mod, first, is not: {log:#?}"
    );
    // The lamp's mod carries on: its picker answers.
    r.give(GEM, 2);
    r.ask("take_one");
    assert_eq!(r.picker(), [2, 0], "the lamp's mod still runs");
    r.server.shutdown().unwrap();
}

/// [decided under the owner's delegation, 2026-11-15] A bag that refuses the mod
/// fails the run in words: its take.
#[test]
fn a_bag_that_refuses_the_mod_fails_a_take_in_words() {
    // A bag that lets the mod in: the take and the give work.
    let mut r = rig("open");
    r.give(GEM, 3);
    r.ask("take_one");
    r.ask("give_one");
    assert_eq!(r.picker(), [3, 1], "took three, gave one");
    let held: u32 = r.stacks(GEM).iter().map(|s| s.2).sum();
    assert_eq!(held, 4, "the three put back and the one made");
    let n = r.notices();
    assert!(n.is_empty(), "{n:#?}");
    r.server.shutdown().unwrap();

    // A bag its owner's alone: the take fails its run, saying why.
    let mut r = rig("sealed");
    r.give(GEM, 3);
    r.ask("take_one");
    let took = r.notices();
    assert_eq!(took.len(), 1, "the take failed its run: {took:#?}");
    assert!(
        took[0].contains("doesn't let this mod") && took[0].contains("access list"),
        "in words naming the bag's access list: {}",
        took[0]
    );
    assert_eq!(r.picker(), [0, 0], "the run kept nothing");
    let held: u32 = r.stacks(GEM).iter().map(|s| s.2).sum();
    assert_eq!(held, 3, "the bag as it was");
    r.server.shutdown().unwrap();
}

/// [C11; decided under the owner's delegation, 2026-11-15] `Item.name` is `text`: it
/// leaves the mod as the item's kind, for each reader's machine to name in its own
/// language.
#[test]
fn an_items_name_goes_out_as_its_kind_for_each_reader() {
    let mut r = rig("open");
    r.ask("name");
    r.ticks(20);
    let told = r.player.told().to_vec();
    let n = r.notices();
    assert!(n.is_empty(), "{n:#?}");
    assert_eq!(told.len(), 1, "told once: {told:#?}");
    assert_eq!(
        told[0],
        manifold_l10n_types::LocalizedText::new(manifold_l10n_types::PLAIN_KEY)
            .arg("text", manifold_l10n_types::LocArg::Item(GEM.into())),
        "the engine's plain text, the gem's kind its argument"
    );
    r.server.shutdown().unwrap();
}

/// [decided under the owner's delegation, 2026-11-15] A bag that refuses the mod
/// fails the run in words: its give, as its take does, never as a full bag.
#[test]
fn a_bag_that_refuses_the_mod_fails_a_give_in_words() {
    let mut r = rig("sealed");
    r.give(GEM, 3);
    r.ask("give_one");
    let gave = r.notices();
    assert_eq!(gave.len(), 1, "the give failed its run: {gave:#?}");
    assert!(
        gave[0].contains("doesn't let this mod put items in it") && gave[0].contains("access list"),
        "in words naming the bag's access list: {}",
        gave[0]
    );
    assert_eq!(r.picker(), [0, 0], "the run kept nothing");
    let held: u32 = r.stacks(GEM).iter().map(|s| s.2).sum();
    assert_eq!(held, 3, "the bag as it was");
    r.server.shutdown().unwrap();
}

/// [C11; decided under the owner's delegation, 2026-11-15] Each reader reads an
/// item's name in their own language: the plain text whose whole message is the
/// item, formatted as a reader's machine formats it, is the kind's name from the
/// mod's catalogs in that reader's language.
#[test]
fn an_items_name_reads_in_each_readers_language() {
    use manifold_l10n::{CatalogFile, Catalogs, Localizer};
    let mut r = rig("open");
    r.ask("name");
    r.ticks(20);
    let told = r.player.told().to_vec();
    assert_eq!(told.len(), 1, "told once: {told:#?}");
    let locales = support::repo().join("tests/mods").join(MOD).join("locales");
    let mut catalogs = Catalogs::with_engine();
    catalogs.add_mod(
        MOD,
        "en",
        ["en", "fr"].map(|lang| CatalogFile {
            locale: lang.into(),
            name: "items.ftl".into(),
            source: std::fs::read_to_string(locales.join(lang).join("items.ftl"))
                .expect("the mod's catalog"),
        }),
    );
    let read = |lang: &str| Localizer::new(&catalogs, lang, true).format(&told[0]);
    assert_eq!(read("en"), "Gem", "an English reader");
    assert_eq!(read("fr"), "Gemme", "a French reader");
    r.server.shutdown().unwrap();
}
