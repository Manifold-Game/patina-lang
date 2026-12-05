//! Decided rules of items only a running engine shows (decision-proofs, unit
//! r7/proofs-4, fork E), on the test mod `tests/mods/patina-r7-proofs-4-e`: each
//! player's body carries its `Picker` and a container of one of its layouts (`open`,
//! which lets the mod in, with a ring slot; `sealed`, its owner's alone).
//!
//! - `a_ring_is_active_only_in_the_slot_its_data_lists`: the ring's kind lists the
//!   mod's ring slot (`manifold:equippable`), a slot the mod declares in data
//!   (`data/equipment_slots/`) and the bag's layout places: in the bag it is inert; put
//!   in the ring slot it hears `on equipped` with `.equipment("…:ring")`; taken out, `on
//!   unequipped`.
//! - `a_second_mod_offering_a_trait_on_one_kind_is_refused_at_load`: a second mod
//!   offers the lamp mod's `Glowing` on its own item, and its data lists that item on
//!   the lamp's kind: the kind's stacks would have two callees for `glow`, so the
//!   engine refuses the later mod when the mods load, saying so, and the lamp's mod
//!   carries on.
//! - `a_bag_that_refuses_the_mod_fails_the_run_in_words`: with the `sealed` bag, the
//!   picker's take and give each fail the run, in words naming the bag's access list;
//!   with the `open` bag, both work.
//! - `an_items_name_reads_in_each_readers_language`: the picker tells its player a
//!   gem's `name` (`text`): it arrives as the engine's plain text with the kind as an
//!   `Item` argument, which an English reader's machine reads as "Gem" and a French
//!   one's as "Gemme", from the mod's catalogs.

mod support;

use std::path::{Path, PathBuf};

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
    tmp: tempfile::TempDir,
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
        tmp,
    }
}

fn log_level() -> manifold_mod_test::Level {
    manifold_mod_test::Level::Info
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

    /// The mod's script log: each line's words.
    fn script_log(&mut self) -> Vec<String> {
        self.server
            .with_world(|world| {
                world
                    .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                    .logs()
                    .filter(|l| l.module.as_str() == MOD)
                    .map(|l| l.message.clone())
                    .collect()
            })
            .unwrap()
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
    let off_before = before.get(1).copied().unwrap_or(0);

    // In the bag it is inert: a few more ticks hear nothing.
    r.ticks(20);
    assert_eq!(r.stacks(RING)[0].3, before, "inert in the bag");

    // Into the ring slot: active there, hearing which slot.
    r.move_within((0, 0), (1, 0));
    let worn = r.stacks(RING);
    assert_eq!((worn[0].0, worn[0].1), (1, 0), "in the ring slot");
    assert_eq!(
        worn[0].3,
        vec![worn_before + 1, off_before, 1],
        "equipped once, in the mod's ring slot"
    );

    // Out again: unequipped.
    r.move_within((1, 0), (0, 2));
    r.ticks(20);
    let off = r.stacks(RING);
    eprintln!("the ring's log: {:?}", r.script_log());
    eprintln!("notices: {:?}", r.notices());
    eprintln!(
        "equips: {:#?}",
        r.server
            .log()
            .into_iter()
            .filter(|l| l.message.contains("items: holder") || l.message.contains("ring"))
            .map(|l| l.message)
            .collect::<Vec<_>>()
    );
    assert_eq!((off[0].0, off[0].1), (0, 2));
    assert_eq!(
        off[0].3,
        vec![worn_before + 1, off_before + 1, 1],
        "unequipped once, and not equipped again in the bag"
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
/// fails the run in words: its take and its give.
#[test]
fn a_bag_that_refuses_the_mod_fails_the_run_in_words() {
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

    // A bag its owner's alone: each run fails, saying why.
    let mut r = rig("sealed");
    r.give(GEM, 3);
    r.ask("take_one");
    let took = r.notices();
    assert_eq!(took.len(), 1, "the take failed its run: {took:#?}");
    eprintln!("take: {}", took[0]);
    assert!(
        took[0].contains("doesn't let this mod") && took[0].contains("access list"),
        "in words naming the bag's access list: {}",
        took[0]
    );
    r.ask("give_one");
    let gave = r.notices();
    eprintln!(
        "after the give: picker {:?}, gems {:?}, log {:#?}",
        r.picker(),
        r.stacks(GEM),
        r.server
            .log()
            .iter()
            .filter(|l| l.level <= log_level())
            .map(|l| l.message.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(gave.len(), 2, "the give failed its run too: {gave:#?}");
    eprintln!("give: {}", gave[1]);
    assert!(
        gave[1].contains("doesn't let this mod put items in it") && gave[1].contains("access list"),
        "in words: {}",
        gave[1]
    );
    assert_eq!(r.picker(), [0, 0], "neither run kept anything");
    let held: u32 = r.stacks(GEM).iter().map(|s| s.2).sum();
    assert_eq!(held, 3, "the bag as it was");
    r.server.shutdown().unwrap();
}

/// A reader of `locale`, with the mod's catalogs in English and French as its
/// machine has them.
fn reader(dir: &Path, locale: &str) -> manifold_l10n::Localizer {
    let files: Vec<_> = ["en", "fr"]
        .into_iter()
        .map(|lang| manifold_l10n::CatalogFile {
            locale: lang.into(),
            name: "items.ftl".into(),
            source: std::fs::read_to_string(dir.join(format!("locales/{lang}/items.ftl")))
                .expect("the mod's catalog"),
        })
        .collect();
    let mut catalogs = manifold_l10n::Catalogs::with_engine();
    catalogs.add_mod(MOD, "en", files);
    manifold_l10n::Localizer::new(&catalogs, locale, true)
}

/// Text as read, without the marks that isolate an argument's direction.
fn plain(s: String) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
        .collect()
}

/// [C11; decided under the owner's delegation, 2026-11-15] `Item.name` is `text`: each
/// reader sees the item's name in their own language.
#[test]
fn an_items_name_reads_in_each_readers_language() {
    let mut r = rig("open");
    r.ask("name");
    r.ticks(20);
    let told = r.player.told().to_vec();
    let n = r.notices();
    assert!(n.is_empty(), "{n:#?}");
    assert_eq!(told.len(), 1, "told once: {told:#?}");
    assert_eq!(
        told[0].key,
        manifold_l10n_types::PLAIN_KEY,
        "the engine's plain text, the name an argument: {:?}",
        told[0]
    );
    eprintln!("told: {:?}", told[0]);
    let dir = r.tmp.path().join(MOD);
    let en = plain(reader(&dir, "en").format(&told[0]));
    let fr = plain(reader(&dir, "fr").format(&told[0]));
    eprintln!("en: {en}\nfr: {fr}");
    assert_eq!(en, "Gem", "an English reader");
    assert_eq!(fr, "Gemme", "a French reader");
    r.server.shutdown().unwrap();
}
