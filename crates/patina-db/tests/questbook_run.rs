//! Rung 13, stage 4: the questbook of `examples/scripts/11-questbook`, linked, run
//! on the scripted host as the engine would run it. The host gains what the
//! questbook asks of the engine: a kind of data's entries and revision, the
//! connected players, teams and their members, a bag to count, the time, and
//! items minted and received. Every answer is laid out by the engine's own WIT.
//! Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use patina_db::Db;
use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_wasm::abi::Types;
use review_backend_support::*;

/// The questbook's scripts in one mod with the base library's own scripts of what it
/// names (base-items' purse, base-quests' stream and its `Happened`, base-teams'
/// party), so the scripted host runs one module; the e2e loads them as the packs
/// they are (ladder-on-base 2).
fn scripts() -> Vec<(String, String)> {
    let ex = |f: &str| read(&format!("examples/scripts/11-questbook/{f}"));
    vec![
        ("questbook.pta".into(), ex("questbook.pta")),
        ("quests.pta".into(), ex("quests.pta")),
        ("tasks.pta".into(), ex("tasks.pta")),
        ("progress.pta".into(), ex("progress.pta")),
        ("rewards.pta".into(), ex("rewards.pta")),
        (
            "base__coins.pta".into(),
            read_base("base-items/scripts/coins.pta"),
        ),
        (
            "base__happenings.pta".into(),
            read_base("base-quests/scripts/happenings.pta"),
        ),
        (
            "base__teams.pta".into(),
            read_base("base-teams/scripts/teams.pta"),
        ),
    ]
}

/// The example's chapter.
const CHAPTER: &str = "Chapter(
    id: \"game:harvest\",
    title: \"The First Harvest\",
    icon: \"game:wheat\",
    quests: [
        (id: \"first_seeds\", title: \"Seeds of Change\", at: (x: 0, y: 0),
         tasks: [(id: \"seeds\", kind: Collect(item: \"base:wheat_seeds\", count: 16))],
         rewards: [(id: \"bread\", kind: Items(item: \"base:bread\", count: 4))]),
        (id: \"night_gardener\", title: \"Night Gardener\", at: (x: 2, y: 0),
         requires: [\"first_seeds\"],
         tasks: [(id: \"petals\", kind: Collect(item: \"game:night_petal\", count: 8)),
                 (id: \"golem\", kind: Kill(creature: \"frostcraft:ice_golem\", count: 1))],
         rewards: [(id: \"lantern\", kind: Items(item: \"game:moon_lantern\", count: 1)),
                   (id: \"coins\", kind: CoinReward(amount: 50))]),
    ],
)
";

/// A quest as a chapter's bytes hold it: its id, title, `requires`, tasks (id, kind,
/// the item or creature, count) and rewards (id, item, count).
#[derive(Clone)]
struct Q {
    id: &'static str,
    was: Vec<&'static str>,
    title: &'static str,
    requires: Vec<&'static str>,
    tasks: Vec<(&'static str, &'static str, &'static str, i64)>,
    /// A task's old ids (Q7): the task's id, then one it had.
    task_was: Vec<(&'static str, &'static str)>,
    rewards: Vec<(&'static str, &'static str, i64)>,
}

/// The example's two quests, `CoinReward` left out (E7).
fn harvest() -> Vec<Q> {
    vec![
        Q {
            id: "first_seeds",
            was: vec![],
            title: "Seeds of Change",
            requires: vec![],
            tasks: vec![("seeds", "Collect", "base:wheat_seeds", 16)],
            task_was: vec![],
            rewards: vec![("bread", "base:bread", 4)],
        },
        Q {
            id: "night_gardener",
            was: vec![],
            title: "Night Gardener",
            requires: vec!["first_seeds"],
            tasks: vec![
                ("petals", "Collect", "game:night_petal", 8),
                ("golem", "Kill", "frostcraft:ice_golem", 1),
            ],
            task_was: vec![],
            rewards: vec![("lantern", "game:moon_lantern", 1), ("coins", "", 50)],
        },
    ]
}

/// A chapter's canonical bytes, as the engine's data stage freezes them: the root's
/// fields but its `id` (the entry's key), defaults filled in, a trait's value its
/// struct's name and fields. Every quest at `(0, 0)`, visible, not optional, not
/// retired.
fn chapter(quests: &[Q]) -> Vec<u8> {
    chapter_retiring(quests, &[])
}

/// [`chapter`], with the quests `retired` retired.
fn chapter_retiring(quests: &[Q], retired: &[&str]) -> Vec<u8> {
    let mut b = Bytes::default()
        .text("The First Harvest")
        .text("game:wheat")
        .int(0)
        .uint(quests.len() as u64);
    for q in quests {
        b = b.text(q.id).uint(q.was.len() as u64);
        for w in &q.was {
            b = b.text(w);
        }
        b = b.text(q.title).int(0).int(0);
        b = b.uint(q.requires.len() as u64);
        for r in &q.requires {
            b = b.text(r);
        }
        b = b.uint(0).uint(0).byte(0).uint(q.tasks.len() as u64);
        for (id, kind, key, count) in &q.tasks {
            let was: Vec<&str> = q
                .task_was
                .iter()
                .filter(|(t, _)| t == id)
                .map(|(_, w)| *w)
                .collect();
            // `was: [string]?`: none, or there and its ids.
            b = b.text(id);
            b = match was.is_empty() {
                true => b.byte(0),
                false => {
                    let mut b = b.byte(1).uint(was.len() as u64);
                    for w in was {
                        b = b.text(w);
                    }
                    b
                }
            };
            b = b.text(kind).text(key).int(*count);
        }
        b = b.uint(q.rewards.len() as u64);
        for (id, item, count) in &q.rewards {
            // No item: the currency's `CoinReward(amount:)`.
            b = match *item {
                "" => b.text(id).text("CoinReward").int(*count),
                _ => b.text(id).text("Items").text(item).int(*count),
            };
        }
        b = b.byte(u8::from(retired.contains(&q.id)));
    }
    b.done()
}

fn chapter_bytes() -> Vec<u8> {
    chapter(&harvest())
}

/// The corpus's assets with the questbook folder's own: every player carries the
/// currency's purse.
fn questbook_assets() -> patina_sema::Assets {
    let mut a = assets();
    let folder = patina_sema::Assets::parse(&read("examples/scripts/11-questbook/assets.txt"));
    for (key, kind) in folder.iter() {
        a.add(kind, key);
    }
    // base-teams' other kinds, inline here as the mod's own (`game:party` is the corpus's).
    for key in ["game:guild", "game:side"] {
        a.add("team_kind", key);
    }
    a
}

fn questbook(backend: &Arc<patina_manifold::Backend>) -> patina_manifold::Linked {
    questbook_of(backend, scripts(), CHAPTER)
}

/// The questbook of `scripts`, with the chapter `chapter` as its data file.
fn questbook_of(
    backend: &Arc<patina_manifold::Backend>,
    scripts: Vec<(String, String)>,
    chapter: &str,
) -> patina_manifold::Linked {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(questbook_assets());
    for (path, text) in scripts {
        db.set_file(&format!("scripts/{path}"), text);
    }
    db.set_data("data/quests/harvest.ron", chapter.to_string());
    // The questbook is a realm component: it hears `player_joined` on the carrier.
    db.set_data(
        "scope_components/realm.ron",
        read("tests/mods/patina-quests/data/scope_components/realm.ron"),
    );
    linked(db.build(MOD, &Default::default()))
}

/// A connected player: their connection, lasting id and body.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Player {
    peer: u64,
    high: u64,
    low: u64,
    body: u64,
    body_id: u64,
}

impl Player {
    /// The text `player.id` gives: the lasting id as a UUID.
    fn id(&self) -> String {
        let h = format!("{:016x}{:016x}", self.high, self.low);
        format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        )
    }
}

/// What the engine holds for the questbook's run.
#[derive(Default)]
struct World {
    now_ms: i64,
    revision: u64,
    chapters: Vec<(String, Vec<u8>)>,
    players: Vec<Player>,
    /// Each body's bag, by item kind.
    bags: BTreeMap<u64, BTreeMap<String, u64>>,
    /// Lasting id to handle, for what the run finds again.
    handles: BTreeMap<u64, u64>,
    /// A team's lasting id and its members' ids; and each player's team of a kind.
    teams: BTreeMap<u64, Vec<(u64, u64)>>,
    team_of: BTreeMap<(u64, u64, String), u64>,
    /// Stacks minted (kind, count, reason) and received (held, by whom).
    minted: Vec<(String, u32, String)>,
    received: Vec<(u32, u64, u64)>,
    /// Amounts minted (kind, count, reason), and each held value put in a cell
    /// (held, the cell's component and path).
    coined: Vec<(String, u64, String)>,
    put: Vec<(u32, String, String)>,
    /// What `print.warn` wrote.
    warnings: Vec<String>,
    /// The bag a `containers-of` asked about, for the `count` after it.
    asked_bag: u64,
    /// What `take-events` hands the world system next (`alone`'s runs).
    events: Vec<u8>,
}

/// The engine's answers for the questbook's imports, against `world`.
fn engine(h: &mut Scripted, backend: &patina_manifold::Backend, world: Rc<RefCell<World>>) {
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let size = |ty| t.layouts.size(&ty);
    let iface = |p: &str| format!("manifold:{p}@{v}");

    // data-kinds: every entry of a kind, and its revision.
    let ret = t
        .result_of(&iface("storage/data-kinds"), "entries")
        .unwrap();
    let (po, ok, _) = t.result_payload(&ret).unwrap();
    let entry = t.list_element(&ok.unwrap()).unwrap();
    let (esize, (key_off, _), (bytes_off, _)) = (
        size(entry),
        t.field(&entry, "key").unwrap(),
        t.field(&entry, "bytes").unwrap(),
    );
    let w = Rc::clone(&world);
    h.on("manifold:storage/data-kinds#entries", move |cx, args| {
        let rp = args[2].i32() as u32;
        let all = w.borrow().chapters.clone();
        let mut table = vec![0u8; esize as usize * all.len()];
        for (i, (key, bytes)) in all.iter().enumerate() {
            let at = i * esize as usize;
            let k = cx.alloc(key.as_bytes());
            let b = cx.alloc(bytes);
            for (off, v) in [
                (key_off, k),
                (key_off + 4, key.len() as u32),
                (bytes_off, b),
                (bytes_off + 4, bytes.len() as u32),
            ] {
                table[at + off as usize..at + off as usize + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        let at = cx.alloc(&table);
        cx.u8(rp, 0);
        cx.u32(rp + po, at);
        cx.u32(rp + po + 4, all.len() as u32);
        Ok(vec![])
    });
    let w = Rc::clone(&world);
    h.on("manifold:storage/data-kinds#revision", move |_, _| {
        Ok(vec![Val::I64(w.borrow().revision as i64)])
    });

    // The time.
    let w = Rc::clone(&world);
    h.on("manifold:world/world-time#now-ms", move |_, _| {
        Ok(vec![Val::I64(w.borrow().now_ms)])
    });
    h.on("manifold:world/world-time#tick", move |_, _| {
        Ok(vec![Val::I64(1)])
    });

    // An entity found again by its lasting id.
    let ret = t.result_of(&iface("entity/entity"), "resolve-id").unwrap();
    let (po, ok, _) = t.result_payload(&ret).unwrap();
    let (opo, _) = t.option_payload(&ok.unwrap()).unwrap();
    let w = Rc::clone(&world);
    h.on("manifold:entity/entity#resolve-id", move |cx, args| {
        let id = args[0].i64() as u64;
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        match w.borrow().handles.get(&id) {
            Some(handle) => {
                cx.u8(rp + po, 1);
                cx.u64(rp + po + opo, *handle);
            }
            None => cx.u8(rp + po, 0),
        }
        Ok(vec![])
    });

    // The connected players, and one found directly (E13).
    let w = Rc::clone(&world);
    players_mocks(h, backend, move || {
        w.borrow()
            .players
            .iter()
            .map(|p| Connected {
                peer: p.peer,
                high: p.high,
                low: p.low,
                body: Some((p.body, p.body_id)),
            })
            .collect()
    });

    // Teams: a player's team of a kind, and a team's members.
    let ret = t.result_of(&iface("entity/teams"), "team-of").unwrap();
    let (topo, _) = t.option_payload(&ret).unwrap();
    let w = Rc::clone(&world);
    h.on("manifold:entity/teams#team-of", move |cx, args| {
        let (high, low) = (args[0].i64() as u64, args[1].i64() as u64);
        let kind = cx.text(args[2], args[3]);
        let rp = args[4].i32() as u32;
        match w.borrow().team_of.get(&(high, low, kind)) {
            Some(team) => {
                cx.u8(rp, 1);
                cx.u64(rp + topo, *team);
            }
            None => cx.u8(rp, 0),
        }
        Ok(vec![])
    });
    let ret = t.result_of(&iface("entity/teams"), "members").unwrap();
    let (mpo, _, _) = t.result_payload(&ret).unwrap();
    let w = Rc::clone(&world);
    h.on("manifold:entity/teams#members", move |cx, args| {
        let team = args[0].i64() as u64;
        let rp = args[1].i32() as u32;
        match w.borrow().teams.get(&team) {
            Some(members) => {
                let mut table = Vec::new();
                for (high, low) in members {
                    table.extend_from_slice(&high.to_le_bytes());
                    table.extend_from_slice(&low.to_le_bytes());
                }
                let at = cx.alloc(&table);
                cx.u8(rp, 0);
                cx.u32(rp + mpo, at);
                cx.u32(rp + mpo + 4, members.len() as u32);
            }
            // No such team: `gone`.
            None => {
                cx.u8(rp, 1);
                cx.u8(rp + mpo, 1);
            }
        }
        Ok(vec![])
    });

    // A body's bag: one container, and a kind's count in it.
    let ret = t
        .result_of(&iface("item/containers"), "containers-of")
        .unwrap();
    let csize = size(t.list_element(&ret).unwrap());
    let w = Rc::clone(&world);
    h.on("manifold:item/containers#containers-of", move |cx, args| {
        w.borrow_mut().asked_bag = args[0].i64() as u64;
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&vec![0u8; csize as usize]);
        cx.u32(rp, at);
        cx.u32(rp + 4, 1);
        Ok(vec![])
    });
    let ret = t.result_of(&iface("item/containers"), "count").unwrap();
    let (cpo, _, _) = t.result_payload(&ret).unwrap();
    let w = Rc::clone(&world);
    h.on("manifold:item/containers#count", move |cx, args| {
        let n = args.len();
        let kind = cx.text(args[n - 3], args[n - 2]);
        let rp = args[n - 1].i32() as u32;
        let world = w.borrow();
        let held = world
            .bags
            .get(&world.asked_bag)
            .and_then(|b| b.get(&kind))
            .copied()
            .unwrap_or(0);
        cx.u8(rp, 0);
        cx.u64(rp + cpo, held);
        Ok(vec![])
    });

    // The script log: what `print.warn` writes.
    let levels = t
        .param_of(&iface("core/diagnostics"), "log", "level")
        .unwrap();
    let warn = t.case(&levels, "warn").unwrap() as i32;
    let w = Rc::clone(&world);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        if args[0].i32() == warn {
            w.borrow_mut().warnings.push(cx.text(args[1], args[2]));
        }
        Ok(vec![])
    });

    // An asset setting's key, by its dense id: the questbook's `shared_by` is the
    // party's team kind, id 0 here.
    let ret = t.result_of(&iface("entity/entity"), "asset-key").unwrap();
    let (kpo, ok, _) = t.result_payload(&ret).unwrap();
    let (kopo, _) = t.option_payload(&ok.unwrap()).unwrap();
    h.on("manifold:entity/entity#asset-key", move |cx, args| {
        let registry = cx.text(args[0], args[1]);
        let key = match (registry.as_str(), args[2].i32()) {
            ("manifold:team-kind", 0) => Some("game:party"),
            _ => None,
        };
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        match key {
            Some(k) => {
                let at = cx.alloc(k.as_bytes());
                cx.u8(rp + kpo, 1);
                cx.u32(rp + kpo + kopo, at);
                cx.u32(rp + kpo + kopo + 4, k.len() as u32);
            }
            None => cx.u8(rp + kpo, 0),
        }
        Ok(vec![])
    });

    // Items: minted with a reason, and received by a player.
    let ret = t.result_of(&iface("item/amounts"), "mint-stack").unwrap();
    let (spo, _, _) = t.result_payload(&ret).unwrap();
    let w = Rc::clone(&world);
    h.on("manifold:item/amounts#mint-stack", move |cx, args| {
        let kind = cx.text(args[0], args[1]);
        let count = args[2].i32() as u32;
        let reason = cx.text(args[5], args[6]);
        let rp = args[7].i32() as u32;
        let mut world = w.borrow_mut();
        world.minted.push((kind, count, reason));
        cx.u8(rp, 0);
        cx.u32(rp + spo, world.minted.len() as u32);
        Ok(vec![])
    });
    // Amounts: minted with a reason, and put in a cell. Their held values
    // follow the stacks'.
    let ret = t.result_of(&iface("item/amounts"), "mint").unwrap();
    let (apo, _, _) = t.result_payload(&ret).unwrap();
    let w = Rc::clone(&world);
    h.on("manifold:item/amounts#mint", move |cx, args| {
        let kind = cx.text(args[0], args[1]);
        let count = args[2].i64() as u64;
        let reason = cx.text(args[3], args[4]);
        let rp = args[5].i32() as u32;
        let mut world = w.borrow_mut();
        world.coined.push((kind, count, reason));
        cx.u8(rp, 0);
        cx.u32(rp + apo, 100 + world.coined.len() as u32);
        Ok(vec![])
    });
    let w = Rc::clone(&world);
    h.on("manifold:item/amounts#put", move |cx, args| {
        let held = args[0].i32() as u32;
        let component = cx.text(args[2], args[3]);
        let path = cx.text(args[4], args[5]);
        w.borrow_mut().put.push((held, component, path));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let w = Rc::clone(&world);
    h.on("manifold:item/amounts#receive", move |cx, args| {
        let held = args[0].i32() as u32;
        let (high, low) = (args[1].i64() as u64, args[2].i64() as u64);
        let rp = args[3].i32() as u32;
        w.borrow_mut().received.push((held, high, low));
        cx.u8(rp, 0);
        Ok(vec![])
    });
}

/// Give `entity` every part of the mod whose local id starts with `local`, at its
/// declared default.
fn give(h: &mut Scripted, decls: &patina_host::Value, entity: u64, local: &str) {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            let id = text(at(c, "local_id"));
            if id == local || id.starts_with(&format!("{local}--")) {
                h.parts.insert((entity, part(id)), default_of(decls, id));
            }
        }
    }
}

/// The realm's carrier: the questbook's entity.
const CARRIER: (u64, u64) = (1, 100);

const ANNE: Player = Player {
    peer: 7,
    high: 0x0123_4567_89ab_cdef,
    low: 0xfedc_ba98_7654_3210,
    body: 4,
    body_id: 40,
};

/// What happened to a player, as `Happenings` raises it on the realm's carrier.
enum Seen<'a> {
    Picked(&'a str, i64),
    Killed(&'a str),
    /// base's `Happened.entered(zone, amount)`: a zone of this archetype entered.
    Entered(&'a str, i64),
}

/// `happened(player, what)` heard by the questbook on the carrier. A pickup is in
/// the player's bag by then, as the engine has it.
fn happened(run: &mut Run<'_>, world: &Rc<RefCell<World>>, p: Player, what: Seen<'_>) {
    if let Seen::Picked(kind, amount) = what {
        *world
            .borrow_mut()
            .bags
            .entry(p.body)
            .or_default()
            .entry(kind.to_string())
            .or_default() += amount as u64;
    }
    let b = Bytes::default()
        .uint(p.peer)
        .uint(p.high)
        .uint(p.low)
        .uint(p.body)
        .uint(p.body_id);
    let b = match what {
        Seen::Picked(kind, amount) => b.uint(0).text(kind).int(amount),
        Seen::Killed(kind) => b.uint(1).text(kind),
        Seen::Entered(zone, amount) => b.uint(6).text(zone).int(amount),
    };
    let bytes = b.done();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    run.call(
        "patina.dispatch.Questbook.on.game:happenings.happened",
        &[
            Val::I32(1),
            Val::I64(CARRIER.0 as i64),
            Val::I64(CARRIER.1 as i64),
            Val::I64(i64::from(AT)),
            Val::I64(0),
        ],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

/// `QuestProgress`'s owner part on `entity`: its maps' rows, each a key and a value.
fn progress(run: &mut Run<'_>, entity: u64) -> Vec<u8> {
    run.host().parts[&(entity, part("quest_progress--owner"))].clone()
}

/// The counts' rows: each key, then its `Tally`, the count and the kind's name.
fn tallies(b: Bytes, rows: &[(&str, i64, &str)]) -> Bytes {
    let mut b = b.uint(rows.len() as u64);
    for (k, n, kind) in rows {
        b = b.text(k).int(*n).text(kind);
    }
    b
}

/// A map's rows as the part holds them.
fn rows(b: Bytes, rows: &[(&str, i64)]) -> Bytes {
    let mut b = b.uint(rows.len() as u64);
    for (k, v) in rows {
        b = b.text(k).int(*v);
    }
    b
}

#[test]
fn a_player_collects_completes_and_opens_the_next() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    world
        .borrow_mut()
        .bags
        .insert(ANNE.body, [("game:night_petal".to_string(), 3)].into());
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    let mut run = Run::new(&linked, h);

    // The first pickup opens what requires nothing and counts towards it.
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 10));
    let first = "game:harvest/first_seeds";
    let want = rows(Bytes::default(), &[(first, 3)]);
    let want = tallies(want, &[("game:harvest/first_seeds/seeds", 10, "Collect")]);
    let want = rows(want, &[]);
    let want = rows(want, &[]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);

    // The goal reached: done, Anne may claim it, and the next opens with the
    // petals she already has.
    world.borrow_mut().now_ms = 2_000;
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 7));
    let next = "game:harvest/night_gardener";
    let eligible = format!("{first}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(next, 3)]);
    let want = tallies(
        want,
        &[("game:harvest/night_gardener/petals", 3, "Collect")],
    );
    let want = rows(want, &[(first, 2_000)]);
    let want = rows(want, &[(eligible.as_str(), 2_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);

    // A kill and the rest of the petals complete it.
    world.borrow_mut().now_ms = 3_000;
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 5));
    let second = format!("{next}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[]);
    let want = rows(want, &[]);
    let want = rows(want, &[(first, 2_000), (next, 3_000)]);
    let want = rows(
        want,
        &[(eligible.as_str(), 2_000), (second.as_str(), 3_000)],
    );
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// `claim(quest, choice)` from Anne's client: postcard, the quest's full id, and
/// `choice` left out (its default is `none`).
fn claim(run: &mut Run<'_>, p: Player, quest: &str) {
    let bytes = Bytes::default().text(quest).done();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    run.call(
        "patina.request.Questbook.claim",
        &[
            Val::I32(1),
            Val::I64(CARRIER.0 as i64),
            Val::I64(CARRIER.1 as i64),
            Val::I64(p.peer as i64),
            Val::I64(p.high as i64),
            Val::I64(p.low as i64),
            Val::I32(AT as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(0),
        ],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

#[test]
fn a_player_claims_a_done_quest_once() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    let mut run = Run::new(&linked, h);
    let first = "game:harvest/first_seeds";
    let next = "game:harvest/night_gardener";

    // Not done yet: nothing to claim. An id no quest has: the request is dropped.
    claim(&mut run, ANNE, first);
    claim(&mut run, ANNE, "game:harvest/no_such_quest");
    assert!(world.borrow().minted.is_empty());

    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    world.borrow_mut().now_ms = 5_000;
    claim(&mut run, ANNE, first);
    // The bread, minted with the quest as the reason and handed to Anne.
    assert_eq!(
        world.borrow().minted,
        [("base:bread".to_string(), 4, "quest reward".to_string())]
    );
    assert_eq!(world.borrow().received, [(1, ANNE.high, ANNE.low)]);
    let eligible = format!("{first}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(next, 3)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(first, 1_000)]);
    let want = rows(want, &[(eligible.as_str(), 1_000)]);
    let want = rows(want, &[(eligible.as_str(), 5_000)]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);

    // Claimed once only.
    claim(&mut run, ANNE, first);
    assert_eq!(world.borrow().minted.len(), 1);
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// A `CoinReward`: the purse every player carries earns the currency, minting it
/// (base-items' `CoinPurse.earn`, in the questbook's one module here; a call into
/// base-items in the e2e).
#[test]
fn a_coins_reward_is_minted_into_the_players_purse() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    give(&mut h, &decls, ANNE.body, "coin_purse");
    let raised = Rc::new(RefCell::new(Vec::new()));
    realm(&mut h, &backend, Rc::clone(&raised));
    let mut run = Run::new(&linked, h);
    let next = "game:harvest/night_gardener";
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 8));
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    claim(&mut run, ANNE, next);
    let world = world.borrow();
    assert_eq!(
        world.minted,
        [(
            "game:moon_lantern".to_string(),
            1,
            "quest reward".to_string()
        )]
    );
    assert_eq!(
        world.coined,
        [("game:coins".to_string(), 50, "quest reward".to_string())]
    );
    // The 50 minted, held as 101, put in Anne's purse.
    assert_eq!(world.put.len(), 1, "{:?}", world.put);
    assert_eq!(world.put[0].0, 101);
    assert!(world.put[0].1.contains("coin_purse"), "{:?}", world.put);
}

const BOB: Player = Player {
    peer: 0,
    high: 0x1111_2222_3333_4444,
    low: 0x5555_6666_7777_8888,
    body: 0,
    body_id: 0,
};

/// Anne's party: its lasting id and its entity's handle.
const PARTY: (u64, u64) = (9, 900);

#[test]
fn a_partys_progress_is_the_teams_and_every_member_may_claim() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        // Bob is away: a member, with no connection and no body.
        players: vec![ANNE],
        handles: [
            (ANNE.body_id, ANNE.body),
            (CARRIER.1, CARRIER.0),
            (PARTY.1, PARTY.0),
        ]
        .into(),
        teams: [(PARTY.1, vec![(ANNE.high, ANNE.low), (BOB.high, BOB.low)])].into(),
        team_of: [((ANNE.high, ANNE.low, "game:party".to_string()), PARTY.1)].into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    // The team's entity carries its kind's component; the questbook adds its
    // progress there (`team.add(QuestProgress)`).
    give(&mut h, &decls, PARTY.0, "party");
    let mut run = Run::new(&linked, h);
    let alone = progress(&mut run, ANNE.body);
    assert!(
        !run.host()
            .parts
            .contains_key(&(PARTY.0, part("quest_progress--owner")))
    );

    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    // Added, once: each of its parts inserted on the team's entity.
    let inserted: Vec<u64> = run
        .host()
        .writes
        .iter()
        .filter(|w| w.insert && w.entity == PARTY.0)
        .map(|w| w.type_id)
        .collect();
    assert!(
        inserted.contains(&part("quest_progress--owner")),
        "{inserted:?}"
    );
    let first = "game:harvest/first_seeds";
    let next = "game:harvest/night_gardener";
    let anne = format!("{first}/{}", ANNE.id());
    let bob = format!("{first}/{}", BOB.id());
    let want = rows(Bytes::default(), &[(next, 3)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(first, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000), (bob.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, PARTY.0), want);
    // Anne's own progress is as it was: the party's is the team's.
    assert_eq!(progress(&mut run, ANNE.body), alone);

    // Anne claims for herself: the party's progress marks her claim, not Bob's.
    claim(&mut run, ANNE, first);
    assert_eq!(world.borrow().received, [(1, ANNE.high, ANNE.low)]);
    let want = rows(Bytes::default(), &[(next, 3)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(first, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000), (bob.as_str(), 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]).done();
    assert_eq!(progress(&mut run, PARTY.0), want);
}

/// The engine's realms: every player in one realm, `realm`, whose carrier is
/// [`CARRIER`]; and what each `raise` raised (entity, event, its values' bytes).
/// What `raise` raised: the entity's lasting id, the event and its values' bytes.
type Raised = Rc<RefCell<Vec<(u64, String, Vec<u8>)>>>;

fn realm(h: &mut Scripted, backend: &patina_manifold::Backend, raised: Raised) {
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let spaces = format!("manifold:world/world-spaces@{v}");
    let (rpo, _) = t
        .option_payload(&t.result_of(&spaces, "realm-of-player").unwrap())
        .unwrap();
    h.on(
        "manifold:world/world-spaces#realm-of-player",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let name = cx.alloc(b"realm");
            cx.u8(rp, 1);
            cx.u32(rp + rpo, name);
            cx.u32(rp + rpo + 4, 5);
            Ok(vec![])
        },
    );
    let (cpo, _) = t
        .option_payload(&t.result_of(&spaces, "scope-carrier").unwrap())
        .unwrap();
    h.on(
        "manifold:world/world-spaces#scope-carrier",
        move |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 1);
            cx.u64(rp + cpo, CARRIER.0);
            Ok(vec![])
        },
    );
    let entity = format!("manifold:entity/entity@{v}");
    let ret = t.result_of(&entity, "ref-of").unwrap();
    let (po, ok, _) = t.result_payload(&ret).unwrap();
    let (opo, eref) = t.option_payload(&ok.unwrap()).unwrap();
    let (ent_off, _) = t.field(&eref, "entity").unwrap();
    let (id_off, _) = t.field(&eref, "id").unwrap();
    h.on("manifold:entity/entity#ref-of", move |cx, args| {
        let handle = args[0].i64() as u64;
        let rp = args[1].i32() as u32;
        let id = match handle {
            h if h == CARRIER.0 => CARRIER.1,
            h if h == ANNE.body => ANNE.body_id,
            _ => 0,
        };
        cx.u8(rp, 0);
        cx.u8(rp + po, 1);
        cx.u64(rp + po + opo + ent_off, handle);
        cx.u64(rp + po + opo + id_off, id);
        Ok(vec![])
    });
    let summed = Rc::clone(&raised);
    h.on("manifold:entity/messages#raise", move |cx, args| {
        let event = cx.text(args[1], args[2]);
        let values = cx.bytes(args[3], args[4]);
        raised
            .borrow_mut()
            .push((args[0].i64() as u64, event, values));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    // A summed raise: its event named with the total it carries apart (E4).
    h.on("manifold:entity/messages#raise-summed", move |cx, args| {
        let event = cx.text(args[1], args[2]);
        let values = cx.bytes(args[3], args[4]);
        let sum = args[5].i64();
        summed.borrow_mut().push((
            args[0].i64() as u64,
            format!("{event} summed {sum}"),
            values,
        ));
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
}

#[test]
fn a_report_is_raised_on_the_realms_carrier() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    // The key it reports by: a tag of the mod's own (Q11).
    let mut a = assets();
    a.add("tag", "game:tag/visits");
    db.set_assets(a);
    // base-quests' stream and its `Happened`, in the mod.
    db.set_file(
        "scripts/happenings.pta",
        read_base("base-quests/scripts/happenings.pta"),
    );
    db.set_file(
        "scripts/reporter.pta",
        "component Reporter {
    on use(user: Player) {
        user.realm.Happenings.report(user, key: @game:tag/visits, amount: 2)
    }
}
"
        .to_string(),
    );
    let linked = linked(db.build(MOD, &Default::default()));
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    give(&mut h, &decls, CARRIER.0, "happenings");
    give(&mut h, &decls, 2, "reporter");
    let mut run = Run::new(&linked, h);
    run.dispatch("Reporter", "use", (2, 20), (ANNE.body, ANNE.body_id))
        .unwrap();
    // On the carrier, by its lasting id, as `<component>.<event>` (the raising
    // mod's own): Anne, then `.reported(@game:tag/visits)`, its amount, 2, summed apart.
    // The tag travels as its key, `game:visits` (item 657).
    let values = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(2)
        .text("game:visits")
        .done();
    assert_eq!(
        raised.borrow().as_slice(),
        [(
            CARRIER.1,
            "happenings.happened summed 2".to_string(),
            values
        )]
    );
}

/// The engine's `world-info`: the save's own world, `(0, 0)`, in the realm `realm`
/// when one is given, else in none (no world); each world asked, by its id's halves.
fn world_info(
    h: &mut Scripted,
    backend: &patina_manifold::Backend,
    realm: Option<&'static str>,
    asked: Rc<RefCell<Vec<(i64, i64)>>>,
) {
    let t = Types::new(&backend.resolve);
    let v = &backend.resolved.version;
    let spaces = format!("manifold:world/world-spaces@{v}");
    let (po, summary) = t
        .option_payload(&t.result_of(&spaces, "world-info").unwrap())
        .unwrap();
    let (kind_at, _) = t.field(&summary, "kind").unwrap();
    let (realm_at, _) = t.field(&summary, "realm").unwrap();
    let (status_at, _) = t.field(&summary, "status").unwrap();
    h.on("manifold:world/world-spaces#world-info", move |cx, args| {
        asked.borrow_mut().push((args[0].i64(), args[1].i64()));
        let rp = args[args.len() - 1].i32() as u32;
        match realm {
            None => cx.u8(rp, 0),
            Some(name) => {
                let kind = cx.alloc(b"manifold:overworld");
                let name_at = cx.alloc(name.as_bytes());
                cx.u8(rp, 1);
                cx.u32(rp + po + kind_at, kind);
                cx.u32(rp + po + kind_at + 4, 18);
                cx.u32(rp + po + realm_at, name_at);
                cx.u32(rp + po + realm_at + 4, name.len() as u32);
                cx.u8(rp + po + status_at, 1);
            }
        }
        Ok(vec![])
    });
}

/// The reporter of [`a_report_is_raised_on_the_realms_carrier`], through the realm
/// the code runs in (`realm.Happenings`) rather than the player's [O8].
fn realm_reporter(backend: &Arc<patina_manifold::Backend>) -> patina_manifold::Linked {
    let mut db = Db::new(Arc::clone(backend));
    let mut a = assets();
    a.add("tag", "game:tag/visits");
    db.set_assets(a);
    db.set_file(
        "scripts/happenings.pta",
        read_base("base-quests/scripts/happenings.pta"),
    );
    db.set_file(
        "scripts/reporter.pta",
        "component Reporter {
    on use(user: Player) {
        realm.Happenings.report(user, key: @game:tag/visits, amount: 2)
    }
}
"
        .to_string(),
    );
    linked(db.build(MOD, &Default::default()))
}

/// `realm.Happenings` is the component on the carrier of the realm the code's world
/// is in: `world-info` of the save's own world, `(0, 0)`, names the realm, and
/// `scope-carrier` of that realm is where the report is raised [O8].
#[test]
fn a_report_through_the_codes_realm_is_raised_on_its_carrier() {
    let Some(backend) = backend() else { return };
    let linked = realm_reporter(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let asked = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    world_info(&mut h, &backend, Some("realm"), Rc::clone(&asked));
    give(&mut h, &decls, CARRIER.0, "happenings");
    give(&mut h, &decls, 2, "reporter");
    let mut run = Run::new(&linked, h);
    run.dispatch("Reporter", "use", (2, 20), (ANNE.body, ANNE.body_id))
        .unwrap();
    assert_eq!(asked.borrow().as_slice(), [(0, 0)]);
    // The realm it asked the carrier of, by its name.
    let scopes = run
        .host()
        .asked("manifold:world/world-spaces#scope-carrier");
    assert_eq!(scopes.len(), 1);
    assert!(
        run.host()
            .asked("manifold:world/world-spaces#realm-of-player")
            .is_empty(),
        "no player's realm is asked"
    );
    let values = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(2)
        .text("game:visits")
        .done();
    assert_eq!(
        raised.borrow().as_slice(),
        [(
            CARRIER.1,
            "happenings.happened summed 2".to_string(),
            values
        )]
    );
}

/// A world the engine knows nothing of is in no realm: reading its realm's component
/// fails the run in words, and nothing is raised.
#[test]
fn the_codes_realm_read_from_no_world_fails_the_run() {
    let Some(backend) = backend() else { return };
    let linked = realm_reporter(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    world_info(&mut h, &backend, None, Rc::default());
    give(&mut h, &decls, CARRIER.0, "happenings");
    give(&mut h, &decls, 2, "reporter");
    let mut run = Run::new(&linked, h);
    let out = run.dispatch("Reporter", "use", (2, 20), (ANNE.body, ANNE.body_id));
    assert!(out.is_err(), "the run fails: {out:?}");
    let failed = format!("{:?}", run.host().failing);
    assert!(failed.contains("in no realm"), "{failed}");
    assert!(raised.borrow().is_empty());
    assert!(
        run.host()
            .asked("manifold:world/world-spaces#scope-carrier")
            .is_empty()
    );
}

/// The end-to-end test's counter (`tests/mods/patina-worlds/scripts/tally.pta`, run
/// by `e2e/manifold/tests/worlds.rs`) builds: `realm.Tally` reaches the realm's own
/// component through its carrier.
#[test]
fn the_end_to_end_realm_counter_builds() {
    let Some(backend) = backend() else { return };
    let src = read("tests/mods/patina-worlds/scripts/tally.pta");
    linked(build(&backend, &[("tally.pta", &src)]));
}

// ---- stage 6: data edits (spec 1.14) and reloads ---------------------------------------

/// Anne alone, her body carrying her book, at revision 3 of the example's chapter.
fn alone<'m>(
    backend: &patina_manifold::Backend,
    linked: &'m patina_manifold::Linked,
    decls: &patina_host::Value,
) -> (Rc<RefCell<World>>, Run<'m>) {
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, backend, Rc::clone(&world));
    realm(&mut h, backend, Rc::new(RefCell::new(Vec::new())));
    let events = Rc::clone(&world);
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let bytes = events.borrow().events.clone();
        let at = cx.alloc(&bytes);
        cx.u32(rp, at);
        cx.u32(rp + 4, bytes.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    give(&mut h, decls, CARRIER.0, "questbook");
    give(&mut h, decls, ANNE.body, "quest_progress");
    (world, Run::new(linked, h))
}

/// Anne joins: the engine's `PlayerJoined { peer, player, space }`, through the
/// world system.
fn arrive(run: &mut Run<'_>, world: &Rc<RefCell<World>>, backend: &patina_manifold::Backend) {
    let joined = backend
        .bundle
        .schemas
        .variant("HostEvent", "PlayerJoined")
        .unwrap()
        .index as u64;
    let mut record = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(joined)
        .uint(ANNE.peer);
    record.0.extend_from_slice(&lasting(ANNE));
    world.borrow_mut().events = record.uint(0).done();
    run.call("patina.sys.world", &[Val::I32(1)]).unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    world.borrow_mut().events = Vec::new();
}

/// A data edit: the chapter's quests are now `quests`, at the next revision.
fn edit(world: &Rc<RefCell<World>>, quests: &[Q]) {
    let mut w = world.borrow_mut();
    w.chapters = vec![("game:harvest".into(), chapter(quests))];
    w.revision += 1;
}

/// [`edit`], with the quests `retired` retired.
fn edit_retiring(world: &Rc<RefCell<World>>, quests: &[Q], retired: &[&str]) {
    let mut w = world.borrow_mut();
    w.chapters = vec![("game:harvest".into(), chapter_retiring(quests, retired))];
    w.revision += 1;
}

/// A happening the chapter has no task for: what makes Anne's book look again.
fn nudge(run: &mut Run<'_>, world: &Rc<RefCell<World>>) {
    happened(run, world, ANNE, Seen::Picked("base:bread", 1));
}

const FIRST: &str = "game:harvest/first_seeds";
const NEXT: &str = "game:harvest/night_gardener";

#[test]
fn a_player_arriving_with_seeds_is_credited_and_the_sixth_completes() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    // Anne arrives holding ten seeds: her book opens with them (Q3).
    world
        .borrow_mut()
        .bags
        .insert(ANNE.body, [("base:wheat_seeds".to_string(), 10)].into());
    arrive(&mut run, &world, &backend);
    let want = rows(Bytes::default(), &[(FIRST, 3)]);
    let want = tallies(want, &[("game:harvest/first_seeds/seeds", 10, "Collect")]);
    let want = rows(rows(rows(want, &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // Five more: fifteen, counted once each, not done.
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 5));
    let want = rows(Bytes::default(), &[(FIRST, 3)]);
    let want = tallies(want, &[("game:harvest/first_seeds/seeds", 15, "Collect")]);
    let want = rows(rows(rows(want, &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // The sixth completes it.
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 1));
    let eligible = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 3)]);
    let want = tallies(want, &[]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(eligible.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // Arriving again (another realm, a rejoin) changes nothing.
    arrive(&mut run, &world, &backend);
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// A kind of data's entries are decoded once a revision (criterion 4's C06): runs at
/// the revision they were decoded at read what the first one kept, without asking
/// the engine, and a data edit's revision is read anew.
#[test]
fn a_chapter_is_decoded_once_a_revision() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    let entries = |run: &mut Run<'_>| {
        run.host()
            .asked("manifold:storage/data-kinds#entries")
            .len()
    };
    arrive(&mut run, &world, &backend);
    assert_eq!(entries(&mut run), 1, "the first run decodes the chapter");
    for _ in 0..3 {
        happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 1));
    }
    assert_eq!(
        entries(&mut run),
        1,
        "at its revision, the runs after read what it kept"
    );
    let want = rows(Bytes::default(), &[(FIRST, 3)]);
    let want = tallies(want, &[("game:harvest/first_seeds/seeds", 3, "Collect")]);
    let want = rows(rows(rows(want, &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // A data edit: the next run asks again.
    let quests = harvest();
    edit(&world, &quests);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 1));
    assert_eq!(entries(&mut run), 2, "a new revision is decoded anew");
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 1));
    assert_eq!(entries(&mut run), 2);
    // (What a run reads after an edit is the edit tests' below, which go through
    // the same kept decode.)
}

#[test]
fn a_first_kill_counts_once() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    let mut quests = harvest();
    quests[0].tasks = vec![("golem", "Kill", "frostcraft:ice_golem", 2)];
    edit(&world, &quests);
    arrive(&mut run, &world, &backend);
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    let want = rows(Bytes::default(), &[(FIRST, 4)]);
    let want = tallies(want, &[("game:harvest/first_seeds/golem", 1, "Kill")]);
    let want = rows(rows(rows(want, &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// D60: a book that first looked at a happening (it never heard its player arrive)
/// opened its quests then and left the happening out: a first kill was lost.
#[test]
fn a_first_kill_counts_on_a_book_that_never_heard_its_player_arrive() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    let mut quests = harvest();
    quests[0].tasks = vec![("golem", "Kill", "frostcraft:ice_golem", 2)];
    edit(&world, &quests);
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    let want = rows(Bytes::default(), &[(FIRST, 4)]);
    let want = tallies(want, &[("game:harvest/first_seeds/golem", 1, "Kill")]);
    let want = rows(rows(rows(want, &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_quest_a_completion_opens_that_its_credit_covers_is_done_at_once() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    // Night Gardener asks only for the eight petals Anne already holds: the
    // sixteenth seed completes the first, the next opens with its credit, and is
    // done with it. The seeds aren't counted for it.
    let mut quests = harvest();
    quests[1].tasks.retain(|t| t.0 == "petals");
    edit(&world, &quests);
    world
        .borrow_mut()
        .bags
        .insert(ANNE.body, [("game:night_petal".to_string(), 8)].into());
    arrive(&mut run, &world, &backend);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    let first = format!("{FIRST}/{}", ANNE.id());
    let next = format!("{NEXT}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[]);
    let want = tallies(want, &[]);
    let want = rows(want, &[(FIRST, 1_000), (NEXT, 1_000)]);
    let want = rows(want, &[(first.as_str(), 1_000), (next.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn retitled_moved_and_reordered_quests_keep_their_progress() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 10));
    // Retitled, and the two quests in the other order.
    let mut quests = harvest();
    quests[0].title = "The Seeds";
    quests.reverse();
    edit(&world, &quests);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 1));
    // The count goes on; the quest is marked as seen at revision 4.
    let want = rows(Bytes::default(), &[(FIRST, 4)]);
    let want = tallies(want, &[("game:harvest/first_seeds/seeds", 11, "Collect")]);
    let want = rows(rows(rows(want, &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_lowered_goal_completes_what_is_past_it() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 10));
    let mut quests = harvest();
    quests[0].tasks[0].3 = 8;
    edit(&world, &quests);
    world.borrow_mut().now_ms = 2_000;
    nudge(&mut run, &world);
    // Past the new goal: done, Anne eligible, and the next quest open.
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 2_000)]);
    let want = rows(want, &[(anne.as_str(), 2_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_raised_goal_or_an_added_task_leaves_a_done_quest_done() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    let before = progress(&mut run, ANNE.body);
    let mut quests = harvest();
    quests[0].tasks[0].3 = 32;
    quests[0].tasks.push(("more", "Collect", "base:bread", 2));
    edit(&world, &quests);
    nudge(&mut run, &world);
    // Done stays done; the open quest is as it was, at the new revision.
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_ne!(before, want, "the open quest's revision moved");
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_removed_tasks_count_is_dropped() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    // The petals task removed; the golem still to kill.
    let mut quests = harvest();
    quests[1].tasks.remove(0);
    edit(&world, &quests);
    nudge(&mut run, &world);
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_removed_quest_is_dropped_and_its_unclaimed_rewards_warned_about_once() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    // Both quests removed, and one that requires nothing added.
    edit(
        &world,
        &[Q {
            id: "fresh",
            was: vec![],
            title: "Fresh",
            requires: vec![],
            tasks: vec![("t", "Collect", "game:wheat", 2)],
            task_was: vec![],
            rewards: vec![],
        }],
    );
    nudge(&mut run, &world);
    nudge(&mut run, &world);
    assert_eq!(
        world.borrow().warnings,
        [format!(
            "the quest `{FIRST}` was removed with 1 of its rewards unclaimed"
        )]
    );
    // The open quest and its counts gone; what was done and who may claim kept.
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[("game:harvest/fresh", 4)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// D19: removing a quest whose rewards were owed dropped them (with a warning).
/// Retired instead, it never opens again, and who finished it can still claim.
#[test]
fn a_retired_quest_keeps_its_unclaimed_rewards_and_never_opens_again() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    edit_retiring(&world, &harvest(), &["first_seeds"]);
    nudge(&mut run, &world);
    world.borrow_mut().now_ms = 5_000;
    claim(&mut run, ANNE, FIRST);
    assert!(
        world.borrow().warnings.is_empty(),
        "{:?}",
        world.borrow().warnings
    );
    assert_eq!(
        world.borrow().minted,
        [("base:bread".to_string(), 4, "quest reward".to_string())]
    );
    // A book new to the questbook never opens it: only what requires it does
    // not open either.
    let (world, mut run) = alone(&backend, &linked, &decls);
    edit_retiring(&world, &harvest(), &["first_seeds"]);
    nudge(&mut run, &world);
    let want = rows(Bytes::default(), &[]);
    let want = rows(rows(rows(rows(want, &[]), &[]), &[]), &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// D60: a quest a player finished before founding or joining a party could be
/// claimed only after they left, and then a second time from the party's book if
/// the party finished it too. Once per player, from either book.
#[test]
fn a_quest_done_alone_is_claimed_in_a_party_once() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [
            (ANNE.body_id, ANNE.body),
            (CARRIER.1, CARRIER.0),
            (PARTY.1, PARTY.0),
        ]
        .into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    give(&mut h, &decls, PARTY.0, "party");
    let mut run = Run::new(&linked, h);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    // She joins a party, and claims what she did alone.
    {
        let mut w = world.borrow_mut();
        w.teams.insert(PARTY.1, vec![(ANNE.high, ANNE.low)]);
        w.team_of
            .insert((ANNE.high, ANNE.low, "game:party".into()), PARTY.1);
    }
    claim(&mut run, ANNE, FIRST);
    assert_eq!(
        world.borrow().minted,
        [("base:bread".to_string(), 4, "quest reward".to_string())]
    );
    // She leaves: her own book says she has claimed it.
    world
        .borrow_mut()
        .team_of
        .remove(&(ANNE.high, ANNE.low, "game:party".into()));
    claim(&mut run, ANNE, FIRST);
    assert_eq!(world.borrow().minted.len(), 1);
}

#[test]
fn progress_is_saved_and_read_back_after_a_reload() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 10));
    // What the entities carry, as a save holds it.
    let saved = run.host().parts.clone();
    // The questbook built again (a code reload, or the server restarted).
    let again = questbook(&backend);
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    h.parts = saved;
    let mut run = Run::new(&again, h);
    world.borrow_mut().now_ms = 2_000;
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 6));
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 3)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 2_000)]);
    let want = rows(want, &[(anne.as_str(), 2_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_tasks_changed_kind_starts_its_count_again() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    // The petals are a kill now.
    let mut quests = harvest();
    quests[1].tasks[0] = ("petals", "Kill", "frostcraft:ice_golem", 8);
    edit(&world, &quests);
    nudge(&mut run, &world);
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // Counted again for the kill, from nothing.
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = tallies(
        want,
        &[
            ("game:harvest/night_gardener/petals", 1, "Kill"),
            ("game:harvest/night_gardener/golem", 1, "Kill"),
        ],
    );
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

#[test]
fn a_renamed_quest_keeps_its_progress_through_was() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    // `first_seeds` done, its reward unclaimed; `night_gardener` open with petals.
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    // Both renamed, each with the id it had before.
    let mut quests = harvest();
    quests[0].id = "sowing";
    quests[0].was = vec!["first_seeds"];
    quests[1].id = "moonlit";
    quests[1].was = vec!["night_gardener"];
    quests[1].requires = vec!["sowing"];
    edit(&world, &quests);
    nudge(&mut run, &world);
    let sowing = "game:harvest/sowing";
    let moonlit = "game:harvest/moonlit";
    let anne = format!("{sowing}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(moonlit, 4)]);
    let want = tallies(want, &[("game:harvest/moonlit/petals", 3, "Collect")]);
    let want = rows(want, &[(sowing, 1_000)]);
    // Who may claim moved to the new id: a reader of `eligible` there sees what was
    // recorded before the rename.
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // Anne claims the renamed quest once.
    world.borrow_mut().now_ms = 5_000;
    claim(&mut run, ANNE, sowing);
    claim(&mut run, ANNE, sowing);
    assert_eq!(world.borrow().received, [(1, ANNE.high, ANNE.low)]);

    // Renamed again: her claim moves with it, so the quest under its newest id is
    // claimed already.
    quests[0].id = "planting";
    quests[0].was = vec!["sowing"];
    quests[1].requires = vec!["planting"];
    edit(&world, &quests);
    nudge(&mut run, &world);
    let planting = "game:harvest/planting";
    let anne = format!("{planting}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(moonlit, 5)]);
    let want = tallies(want, &[("game:harvest/moonlit/petals", 3, "Collect")]);
    let want = rows(want, &[(planting, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[(anne.as_str(), 5_000)]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    claim(&mut run, ANNE, planting);
    assert_eq!(world.borrow().received.len(), 1);
}

/// Q7: a task renamed in its quest, with the id it had in its `was`, keeps its count;
/// renamed again with its quest, both through `was`, it still does.
#[test]
fn a_renamed_task_keeps_its_count_through_was() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    let mut quests = harvest();
    quests[1].tasks[0].0 = "blooms";
    quests[1].task_was = vec![("blooms", "petals")];
    edit(&world, &quests);
    nudge(&mut run, &world);
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = tallies(
        want,
        &[("game:harvest/night_gardener/blooms", 3, "Collect")],
    );
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);

    // The quest and its task renamed at once.
    quests[1].id = "moonlit";
    quests[1].was = vec!["night_gardener"];
    quests[1].tasks[0].0 = "flowers";
    quests[1].task_was = vec![("flowers", "blooms"), ("flowers", "petals")];
    edit(&world, &quests);
    nudge(&mut run, &world);
    let want = rows(Bytes::default(), &[("game:harvest/moonlit", 5)]);
    let want = tallies(want, &[("game:harvest/moonlit/flowers", 3, "Collect")]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
    // Counted on from there, to its goal.
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 5));
    let want = rows(Bytes::default(), &[("game:harvest/moonlit", 5)]);
    let want = tallies(want, &[("game:harvest/moonlit/flowers", 8, "Collect")]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want);
}

/// Q7: a task struct renamed in code, its old name in its `was` (and the data file
/// edited to the new name), keeps every task's count: the questbook knows the old
/// name through `kind.names` and keeps the count under the new one.
#[test]
fn a_task_struct_renamed_with_was_keeps_every_count() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    let saved = run.host().parts.clone();
    // `Collect` is `Gather` now, and the chapter says so.
    let renamed: Vec<(String, String)> = scripts()
        .into_iter()
        .map(|(path, text)| match path.as_str() {
            "tasks.pta" => {
                let t = text.replace(
                    "pub struct Collect: QuestTask {",
                    "pub struct Gather: QuestTask was Collect {",
                );
                assert_ne!(t, text, "the struct is renamed");
                (path, t)
            }
            _ => (path, text),
        })
        .collect();
    let again = questbook_of(&backend, renamed, &CHAPTER.replace("Collect(", "Gather("));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    h.parts = saved;
    let mut run = Run::new(&again, h);
    let mut quests = harvest();
    for q in &mut quests {
        for t in &mut q.tasks {
            if t.1 == "Collect" {
                t.1 = "Gather";
            }
        }
    }
    edit(&world, &quests);
    nudge(&mut run, &world);
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = tallies(want, &[("game:harvest/night_gardener/petals", 3, "Gather")]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(
        progress(&mut run, ANNE.body),
        want,
        "the count kept, under `Gather`"
    );
}

/// [`a_task_struct_renamed_with_was_keeps_every_count`] without the `was`: the kind
/// is another, and the count starts again.
#[test]
fn a_task_struct_renamed_without_was_starts_its_counts_again() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 3));
    let saved = run.host().parts.clone();
    let renamed: Vec<(String, String)> = scripts()
        .into_iter()
        .map(|(path, text)| match path.as_str() {
            "tasks.pta" => (
                path,
                text.replace(
                    "pub struct Collect: QuestTask {",
                    "pub struct Gather: QuestTask {",
                ),
            ),
            _ => (path, text),
        })
        .collect();
    let again = questbook_of(&backend, renamed, &CHAPTER.replace("Collect(", "Gather("));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    h.parts = saved;
    let mut run = Run::new(&again, h);
    let mut quests = harvest();
    for q in &mut quests {
        for t in &mut q.tasks {
            if t.1 == "Collect" {
                t.1 = "Gather";
            }
        }
    }
    edit(&world, &quests);
    nudge(&mut run, &world);
    let anne = format!("{FIRST}/{}", ANNE.id());
    let want = rows(Bytes::default(), &[(NEXT, 4)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(FIRST, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, ANNE.body), want, "the count dropped");
}

// ---- stage 5: the stream hears the engine's pickups -------------------------------------

#[test]
fn a_pickup_on_a_body_is_raised_on_the_realms_carrier() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    give(&mut h, &decls, CARRIER.0, "happenings");
    give(&mut h, &decls, ANNE.body, "happenings");
    let mut run = Run::new(&linked, h);
    // The engine's `PickedUp` on Anne's body, as the entity system hands it on.
    let item = b"base:wheat_seeds";
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + item.len() as u32 + 8);
    run.m.mem.write(AT, item).unwrap();
    run.call(
        "patina.dispatch.Happenings.picked_up",
        &[
            Val::I32(1),
            Val::I64(ANNE.body as i64),
            Val::I64(ANNE.body_id as i64),
            Val::I64(0),
            Val::I64(0),
            Val::I32(AT as i32),
            Val::I32(item.len() as i32),
            Val::I32(7),
        ],
    )
    .unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    // On the carrier: Anne, then `.picked_up("base:wheat_seeds")`, the 7 apart.
    let values = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(0)
        .text("base:wheat_seeds")
        .done();
    assert_eq!(
        raised.borrow().as_slice(),
        [(
            CARRIER.1,
            "happenings.happened summed 7".to_string(),
            values
        )]
    );
}

/// The engine's `PickedUp` record, as `host-events.take-events` hands it to the
/// entity system: the batch's count, then a record's tick and its
/// `HostEvent::Entity` with the `EntityEvent` bytes.
fn pickup_batch(
    backend: &patina_manifold::Backend,
    p: Player,
    drop: (u64, u64),
    item: &str,
    count: u64,
) -> Vec<u8> {
    let s = &backend.bundle.schemas;
    let entity = s.variant("HostEvent", "Entity").unwrap().index as u64;
    let picked = s.variant("EntityEvent", "PickedUp").unwrap().index as u64;
    let event = Bytes::default()
        .uint(picked)
        .uint(p.body)
        .uint(p.body_id)
        .uint(drop.0)
        .uint(drop.1)
        .text(item)
        .uint(count)
        .done();
    let mut out = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(entity)
        .uint(event.len() as u64);
    out.0.extend_from_slice(&event);
    out.done()
}

/// The entity system run once on `batch`, the questbook's stream on Anne's body
/// and the realm's carrier: what was raised.
fn entity_system(backend: &Arc<patina_manifold::Backend>, batch: Vec<u8>) -> Raised {
    let linked = questbook(backend);
    entity_system_of(
        backend,
        &linked,
        &[(CARRIER.0, "happenings"), (ANNE.body, "happenings")],
        batch,
    )
}

/// The entity system of `linked` run once on `batch`, each entity of `gives`
/// carrying its component: what was raised.
fn entity_system_of(
    backend: &Arc<patina_manifold::Backend>,
    linked: &patina_manifold::Linked,
    gives: &[(u64, &str)],
    batch: Vec<u8>,
) -> Raised {
    entity_system_with(backend, linked, gives, batch, |_| {})
}

/// [`entity_system_of`], with `extra`'s answers over the engine's.
fn entity_system_with(
    backend: &Arc<patina_manifold::Backend>,
    linked: &patina_manifold::Linked,
    gives: &[(u64, &str)],
    batch: Vec<u8>,
    extra: impl FnOnce(&mut Scripted),
) -> Raised {
    let decls = declared(backend, linked);
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, backend, Rc::clone(&world));
    realm(&mut h, backend, Rc::clone(&raised));
    for (entity, local) in gives {
        give(&mut h, &decls, *entity, local);
    }
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&batch);
        cx.u32(rp, at);
        cx.u32(rp + 4, batch.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    for import in [
        "manifold:entity/entity#take-results",
        "manifold:core/tasks#take-due",
        "manifold:core/tasks#take-lost",
    ] {
        h.on(import, |cx, args| {
            let rp = args[args.len() - 1].i32() as u32;
            let at = cx.alloc(&[0]);
            cx.u32(rp, at);
            cx.u32(rp + 4, 1);
            Ok(vec![])
        });
    }
    extra(&mut h);
    let mut run = Run::new(linked, h);
    run.call("patina.sys.entity", &[Val::I32(1)]).unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    raised
}

#[test]
fn the_entity_system_hands_a_pickup_to_the_bodys_stream() {
    let Some(backend) = backend() else { return };
    let batch = pickup_batch(&backend, ANNE, (9, 90), "base:wheat_seeds", 5);
    let raised = entity_system(&backend, batch);
    let values = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(0)
        .text("base:wheat_seeds")
        .done();
    assert_eq!(
        raised.borrow().as_slice(),
        [(
            CARRIER.1,
            "happenings.happened summed 5".to_string(),
            values
        )]
    );
}

/// A lasting id's sixteen bytes, as the engine carries it: high, then low, each
/// big-endian.
fn lasting(p: Player) -> [u8; 16] {
    let mut id = [0; 16];
    id[..8].copy_from_slice(&p.high.to_be_bytes());
    id[8..].copy_from_slice(&p.low.to_be_bytes());
    id
}

/// The engine's `Killed` record (E3), as the entity system takes it: `killer`'s
/// body killed the victim, of the archetype `kind` if it has one.
fn kill_batch(
    backend: &patina_manifold::Backend,
    killer: Player,
    victim: (u64, u64),
    kind: Option<&str>,
) -> Vec<u8> {
    let s = &backend.bundle.schemas;
    let entity = s.variant("HostEvent", "Entity").unwrap().index as u64;
    let killed = s.variant("EntityEvent", "Killed").unwrap().index as u64;
    let mut event = Bytes::default()
        .uint(killed)
        .uint(killer.body)
        .uint(killer.body_id)
        .uint(victim.0)
        .uint(victim.1);
    event = match kind {
        Some(k) => event.byte(1).text(k),
        None => event.byte(0),
    };
    event = event.byte(1);
    event.0.extend_from_slice(&lasting(killer));
    let event = event.uint(3).float(1.5).float(64.0).float(-2.25).done();
    let mut out = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(entity)
        .uint(event.len() as u64);
    out.0.extend_from_slice(&event);
    out.done()
}

#[test]
fn the_entity_system_hands_a_kill_to_the_killers_stream() {
    let Some(backend) = backend() else { return };
    let batch = kill_batch(&backend, ANNE, (9, 90), Some("frostcraft:ice_golem"));
    let raised = entity_system(&backend, batch);
    // On the carrier: Anne, then `.killed("frostcraft:ice_golem")`.
    let values = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(1)
        .text("frostcraft:ice_golem")
        .done();
    assert_eq!(
        raised.borrow().as_slice(),
        [(CARRIER.1, "happenings.happened".to_string(), values)]
    );
}

#[test]
fn a_kill_of_no_archetype_tells_nothing() {
    let Some(backend) = backend() else { return };
    let batch = kill_batch(&backend, ANNE, (9, 90), None);
    let raised = entity_system(&backend, batch);
    assert_eq!(raised.borrow().as_slice(), []);
}

#[test]
fn a_player_entering_a_realm_is_heard_on_its_carrier() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_file(
        "scripts/door.pta",
        "component Door {
    pub event came(player: Player)
    on player_entered_realm(player: Player) { emit came(player) }
}
"
        .to_string(),
    );
    let linked = linked(db.build(MOD, &Default::default()));
    let decls = declared(&backend, &linked);
    // The world system declares bit 30 (E6), and not bit 8.
    let handlers = items(at(&decls, "script.handlers"));
    let world_kinds: Vec<u64> = handlers
        .iter()
        .filter(|h| text(at(h, "system")).contains("world"))
        .map(|h| uint(at(h, "kinds")))
        .collect();
    assert_eq!(world_kinds, [1 << 30], "{handlers:?}");
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    give(&mut h, &decls, CARRIER.0, "door");
    // The carrier asked for: the realm Anne came into, by name.
    let asked = Rc::new(RefCell::new(Vec::new()));
    let t = Types::new(&backend.resolve);
    let spaces = format!("manifold:world/world-spaces@{}", backend.resolved.version);
    let scope = t.param_of(&spaces, "scope-carrier", "scope").unwrap();
    let realm_case = t.case(&scope, "realm").unwrap() as i32;
    let (cpo, _) = t
        .option_payload(&t.result_of(&spaces, "scope-carrier").unwrap())
        .unwrap();
    let seen = Rc::clone(&asked);
    h.on(
        "manifold:world/world-spaces#scope-carrier",
        move |cx, args| {
            // A slot the scope's cases join to `i64` carries the name widened.
            let narrow = |v: Val| match v {
                Val::I64(x) => Val::I32(x as i32),
                v => v,
            };
            let name = cx.text(narrow(args[1]), narrow(args[2]));
            seen.borrow_mut().push((args[0].i32(), name));
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 1);
            cx.u64(rp + cpo, CARRIER.0);
            Ok(vec![])
        },
    );
    // `PlayerEnteredRealm { peer, player, from, to }`, as the world system takes it.
    let entered = backend
        .bundle
        .schemas
        .variant("HostEvent", "PlayerEnteredRealm")
        .unwrap()
        .index as u64;
    let mut record = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(entered)
        .uint(ANNE.peer);
    record.0.extend_from_slice(&lasting(ANNE));
    let batch = record.text("lobby").text("realm").done();
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let at = cx.alloc(&batch);
        cx.u32(rp, at);
        cx.u32(rp + 4, batch.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    let mut run = Run::new(&linked, h);
    run.call("patina.sys.world", &[Val::I32(1)]).unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    assert_eq!(
        asked.borrow().as_slice(),
        [(realm_case, "realm".to_string())]
    );
    let values = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .done();
    assert_eq!(
        raised.borrow().as_slice(),
        [(CARRIER.1, "door.came".to_string(), values)]
    );
}

// ---- a party forms (Q4) -------------------------------------------------------------

/// Cara: connected, with a book of her own.
const CARA: Player = Player {
    peer: 8,
    high: 0x2222_3333_4444_5555,
    low: 0x6666_7777_8888_9999,
    body: 5,
    body_id: 50,
};

/// `TeamJoined { team, player }` for `p`, as the world system takes it.
fn joined_batch(backend: &patina_manifold::Backend, team: u64, p: Player) -> Vec<u8> {
    let joined = backend
        .bundle
        .schemas
        .variant("HostEvent", "TeamJoined")
        .unwrap()
        .index as u64;
    let mut record = Bytes::default().uint(1).uint(1).uint(joined).uint(team);
    record.0.extend_from_slice(&lasting(p));
    record.done()
}

/// The world system run once, on what `take-events` hands it.
fn world_system(run: &mut Run<'_>) {
    run.call("patina.sys.world", &[Val::I32(1)]).unwrap();
    run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
}

#[test]
fn a_partys_founder_brings_their_progress_and_who_joins_later_does_not() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE, CARA],
        handles: [
            (ANNE.body_id, ANNE.body),
            (CARA.body_id, CARA.body),
            (CARRIER.1, CARRIER.0),
            (PARTY.1, PARTY.0),
        ]
        .into(),
        ..World::default()
    }));
    world
        .borrow_mut()
        .bags
        .insert(ANNE.body, [("game:night_petal".to_string(), 3)].into());
    let raised = Rc::new(RefCell::new(Vec::new()));
    let batch = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    give(&mut h, &decls, CARA.body, "quest_progress");
    give(&mut h, &decls, PARTY.0, "party");
    let events = Rc::clone(&batch);
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let bytes = events.borrow().clone();
        let at = cx.alloc(&bytes);
        cx.u32(rp, at);
        cx.u32(rp + 4, bytes.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    let mut run = Run::new(&linked, h);

    // On her own, Anne completes the first quest; Cara starts it.
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 10));
    world.borrow_mut().now_ms = 2_000;
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 7));
    happened(&mut run, &world, CARA, Seen::Picked("base:wheat_seeds", 4));
    let anne_alone = progress(&mut run, ANNE.body);
    let cara_alone = progress(&mut run, CARA.body);

    // Anne founds a party: its book is hers, what she has open, counted and done;
    // who may claim, and who has, stay her own.
    {
        let mut w = world.borrow_mut();
        w.teams.insert(PARTY.1, vec![(ANNE.high, ANNE.low)]);
        w.team_of
            .insert((ANNE.high, ANNE.low, "game:party".into()), PARTY.1);
    }
    *batch.borrow_mut() = joined_batch(&backend, PARTY.1, ANNE);
    world_system(&mut run);
    let first = "game:harvest/first_seeds";
    let next = "game:harvest/night_gardener";
    let want = rows(Bytes::default(), &[(next, 3)]);
    let want = tallies(
        want,
        &[("game:harvest/night_gardener/petals", 3, "Collect")],
    );
    let want = rows(want, &[(first, 2_000)]);
    let want = rows(want, &[]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, PARTY.0), want);
    assert_eq!(progress(&mut run, ANNE.body), anne_alone);

    // Cara joins: the party's book stays as it was, and hers is untouched.
    {
        let mut w = world.borrow_mut();
        w.teams
            .insert(PARTY.1, vec![(ANNE.high, ANNE.low), (CARA.high, CARA.low)]);
        w.team_of
            .insert((CARA.high, CARA.low, "game:party".into()), PARTY.1);
    }
    *batch.borrow_mut() = joined_batch(&backend, PARTY.1, CARA);
    world_system(&mut run);
    assert_eq!(progress(&mut run, PARTY.0), want);
    assert_eq!(progress(&mut run, CARA.body), cara_alone);

    // Anne leaves: she is back on her own book, as she left it.
    {
        let mut w = world.borrow_mut();
        w.teams.insert(PARTY.1, vec![(CARA.high, CARA.low)]);
        w.team_of
            .remove(&(ANNE.high, ANNE.low, "game:party".into()));
    }
    assert_eq!(progress(&mut run, ANNE.body), anne_alone);
    world.borrow_mut().now_ms = 3_000;
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    assert_ne!(progress(&mut run, ANNE.body), anne_alone);
    assert_eq!(progress(&mut run, PARTY.0), want);
}

// ---- stage 5: summed raises (E4) ----------------------------------------------------

/// A mod whose event carries a value whose case sums: a use raises a pickup of 4
/// and a loss; hearing it, the counter says what it heard.
const COUNTER: &str = "pub enum Got { picked(kind: Item, sum amount: int), lost }

component Counter {
    pub event got(what: Got)
    pub event seen(amount: int)
    pub event lost()

    on use(user: Player) {
        emit got(.picked(@base:wheat_seeds, amount: 4))
        emit got(.lost)
    }

    on got(what: Got) {
        match what {
            .picked(kind, amount) => { emit seen(amount) }
            .lost => { emit lost() }
        }
    }
}
";

fn counter(backend: &Arc<patina_manifold::Backend>) -> patina_manifold::Linked {
    linked(build(backend, &[("counter.pta", COUNTER)]))
}

/// [`COUNTER`] without its raises: it only hears `got`, so it imports no summed
/// raise.
fn hearer(backend: &Arc<patina_manifold::Backend>) -> patina_manifold::Linked {
    let text = COUNTER.replace(
        "        emit got(.picked(@base:wheat_seeds, amount: 4))\n        emit got(.lost)\n",
        "",
    );
    assert_ne!(text, COUNTER);
    linked(build(backend, &[("counter.pta", &text)]))
}

#[test]
fn a_case_that_sums_is_raised_summed_and_one_that_doesnt_plainly() {
    let Some(backend) = backend() else { return };
    let linked = counter(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body)].into(),
        ..World::default()
    }));
    let raised = Rc::new(RefCell::new(Vec::new()));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    realm(&mut h, &backend, Rc::clone(&raised));
    give(&mut h, &decls, 2, "counter");
    let mut run = Run::new(&linked, h);
    run.dispatch("Counter", "use", (2, 20), (ANNE.body, ANNE.body_id))
        .unwrap();
    // `.picked`: its kind in the bytes, its amount apart; `.lost` raised plainly.
    let picked = Bytes::default().uint(0).text("base:wheat_seeds").done();
    let lost = Bytes::default().uint(1).done();
    assert_eq!(
        raised.borrow().as_slice(),
        [
            (20, "counter.got summed 4".to_string(), picked),
            (20, "counter.got".to_string(), lost),
        ]
    );
    // The entity system hears both forms of `got` (bits 25 and 31).
    let handlers = items(at(&decls, "script.handlers"));
    let kinds: Vec<u128> = handlers.iter().map(|h| mask(at(h, "kinds"))).collect();
    assert!(
        kinds
            .iter()
            .any(|k| k & (1 << 25) != 0 && k & (1 << 31) != 0),
        "{handlers:?}"
    );
}

/// A `HostEvent::ScriptEventSummed`: the event `key` on `entity`, its `args`,
/// and the total of `raises` raises.
fn summed_record(entity: (u64, u64), key: &str, args: &[u8], sum: i64, raises: u64) -> Bytes {
    let mut b = Bytes::default()
        .uint(31)
        .uint(entity.0)
        .uint(entity.1)
        .text(key)
        .uint(args.len() as u64);
    b.0.extend_from_slice(args);
    b.byte(0).int(sum).uint(raises)
}

/// A `HostEvent::ScriptEvent`, as [`summed_record`] without the total.
fn script_record(
    backend: &patina_manifold::Backend,
    entity: (u64, u64),
    key: &str,
    args: &[u8],
) -> Bytes {
    let v = backend
        .bundle
        .schemas
        .variant("HostEvent", "ScriptEvent")
        .unwrap()
        .index as u64;
    let mut b = Bytes::default()
        .uint(v)
        .uint(entity.0)
        .uint(entity.1)
        .text(key)
        .uint(args.len() as u64);
    b.0.extend_from_slice(args);
    b.byte(0)
}

#[test]
fn a_summed_record_hands_its_total_to_the_summed_value() {
    let Some(backend) = backend() else { return };
    assert_eq!(
        backend
            .bundle
            .schemas
            .variant("HostEvent", "ScriptEventSummed")
            .unwrap()
            .index,
        31
    );
    let linked = hearer(&backend);
    // Three raises merged, 9 in all; then a plain record of 5, which the
    // summed record's total must not reach; then a loss.
    let picked = Bytes::default().uint(0).text("base:wheat_seeds").done();
    let plain = Bytes::default()
        .uint(0)
        .text("base:wheat_seeds")
        .int(5)
        .done();
    let lost = Bytes::default().uint(1).done();
    let key = "game:counter.got";
    // Each record: its tick, then the event.
    let mut batch = Bytes::default().uint(3);
    for record in [
        summed_record((2, 20), key, &picked, 9, 3),
        script_record(&backend, (2, 20), key, &plain),
        script_record(&backend, (2, 20), key, &lost),
    ] {
        batch = batch.uint(1);
        batch.0.extend_from_slice(&record.done());
    }
    let raised = entity_system_of(&backend, &linked, &[(2, "counter")], batch.done());
    assert_eq!(
        raised.borrow().as_slice(),
        [
            (
                20,
                "counter.seen".to_string(),
                Bytes::default().int(9).done()
            ),
            (
                20,
                "counter.seen".to_string(),
                Bytes::default().int(5).done()
            ),
            (20, "counter.lost".to_string(), Vec::new()),
        ]
    );
}

/// base-lib-2: the damage pipeline's events of an entity itself, heard through the
/// `Vitals` host part (what base-vitals' `Health` is written on). A `DamageApplied`
/// record reaches `on vitals.damaged(amount, by, left)` with the amount, its attacker
/// and what is left; a `Died` record with no killer reaches `on vitals.died(by)` with
/// none. A plain `on died` is no event (T7).
#[test]
fn the_pipelines_events_are_heard_through_vitals() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    db.set_file(
        "scripts/hp.pta",
        "component Hp {
    needs vitals: Vitals
    pub event hit(amount: float, left: float)
    pub event hit_by(who: Entity)
    pub event gone()
    pub event gone_by(who: Entity)
    on vitals.damaged(amount: float, by: Entity?, left: float) {
        emit hit(amount, left: left)
        if let who = by { emit hit_by(who) }
    }
    on vitals.died(by: Entity?) {
        if let who = by { emit gone_by(who) } else { emit gone() }
    }
}
"
        .to_string(),
    );
    let linked = linked(db.build(MOD, &Default::default()));
    let s = &backend.bundle.schemas;
    let entity = s.variant("HostEvent", "Entity").unwrap().index as u64;
    let batch = |event: Vec<u8>| {
        let mut out = Bytes::default()
            .uint(1)
            .uint(1)
            .uint(entity)
            .uint(event.len() as u64);
        out.0.extend_from_slice(&event);
        out.done()
    };
    // Anne's body took 3.5 from the carrier, 16.5 left.
    let damaged = s.variant("EntityEvent", "DamageApplied").unwrap().index as u64;
    let mut event = Bytes::default()
        .uint(damaged)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(0)
        .byte(1)
        .uint(CARRIER.0)
        .uint(CARRIER.1)
        .uint(0);
    event.0.extend_from_slice(&3.5f32.to_le_bytes());
    event.0.extend_from_slice(&16.5f32.to_le_bytes());
    let event = event.byte(0).done();
    let raised = entity_system_of(&backend, &linked, &[(ANNE.body, "hp")], batch(event));
    assert_eq!(
        raised.borrow().as_slice(),
        [
            (
                ANNE.body_id,
                "hp.hit".to_string(),
                Bytes::default().float(3.5).float(16.5).done()
            ),
            (
                ANNE.body_id,
                "hp.hit_by".to_string(),
                Bytes::default().uint(CARRIER.0).uint(CARRIER.1).done()
            ),
        ]
    );
    // Anne's body died of the world's doing: no killer.
    let died = s.variant("EntityEvent", "Died").unwrap().index as u64;
    let mut event = Bytes::default()
        .uint(died)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(0)
        .byte(0)
        .byte(0)
        .uint(0);
    for x in [1.0f64, 2.0, 3.0] {
        event.0.extend_from_slice(&x.to_le_bytes());
    }
    let raised = entity_system_of(&backend, &linked, &[(ANNE.body, "hp")], batch(event.done()));
    assert_eq!(
        raised.borrow().as_slice(),
        [(ANNE.body_id, "hp.gone".to_string(), Vec::new())]
    );
    // A plain `on died` is no event of the entity's own (T7).
    let mut db = Db::new(Arc::clone(&backend));
    db.set_file(
        "scripts/plain.pta",
        "component Plain {\n    var n = 0\n    on died(by: Entity) { n += 1 }\n}\n".to_string(),
    );
    let b = db.build(MOD, &Default::default());
    assert!(
        b.diagnostics.iter().any(|d| d.is_error()),
        "{:?}",
        b.diagnostics
    );
}

/// The owner's decision 6 (2026-12-04): where an exact hit landed is heard through
/// `Vitals` as `on vitals.hit(region, by, killed)`, the region of the rig by its key
/// (the engine's `HitRegion` record, straight after the hit's `DamageApplied`). A
/// handler names as many of the three as it wants.
#[test]
fn a_hit_is_heard_through_vitals_by_its_regions_key() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    let mut known = assets();
    patina_manifold::assets::add_hit_regions(
        &mut known,
        "(regions: [(\"head\", \"game:head\"), (\"hips\", \"game:torso\")])",
    );
    db.set_assets(known);
    db.set_file(
        "scripts/hp.pta",
        "component Hp {
    needs vitals: Vitals
    pub event head()
    pub event body()
    pub event by_who(who: Entity)
    pub event finished()
    on vitals.hit(region: HitRegion, by: Entity?, killed: bool) {
        if region == @game:head { emit head() } else { emit body() }
        if let who = by { emit by_who(who) }
        if killed { emit finished() }
    }
}

component Plain {
    needs vitals: Vitals
    pub event struck()
    on vitals.hit() { emit struck() }
}
"
        .to_string(),
    );
    let linked = linked(db.build(MOD, &Default::default()));
    let s = &backend.bundle.schemas;
    let entity = s.variant("HostEvent", "Entity").unwrap().index as u64;
    let batch = |event: Vec<u8>| {
        let mut out = Bytes::default()
            .uint(1)
            .uint(1)
            .uint(entity)
            .uint(event.len() as u64);
        out.0.extend_from_slice(&event);
        out.done()
    };
    let hit = s.variant("EntityEvent", "HitRegion").unwrap().index as u64;
    let record = |region: &str, by: bool, killed: bool| {
        let mut event = Bytes::default()
            .uint(hit)
            .uint(ANNE.body)
            .uint(ANNE.body_id);
        event = match by {
            true => event.byte(1).uint(CARRIER.0).uint(CARRIER.1),
            false => event.byte(0),
        };
        event.text(region).byte(u8::from(killed)).done()
    };
    // The carrier's shot struck Anne's head, and killed her.
    let raised = entity_system_of(
        &backend,
        &linked,
        &[(ANNE.body, "hp"), (ANNE.body, "plain")],
        batch(record("game:head", true, true)),
    );
    let mut got = raised.borrow().clone();
    got.sort();
    let mut want = vec![
        (ANNE.body_id, "hp.head".to_string(), Vec::new()),
        (
            ANNE.body_id,
            "hp.by_who".to_string(),
            Bytes::default().uint(CARRIER.0).uint(CARRIER.1).done(),
        ),
        (ANNE.body_id, "hp.finished".to_string(), Vec::new()),
        (ANNE.body_id, "plain.struck".to_string(), Vec::new()),
    ];
    want.sort();
    assert_eq!(got, want);
    // The world's doing struck her torso, and she lived.
    let raised = entity_system_of(
        &backend,
        &linked,
        &[(ANNE.body, "hp")],
        batch(record("game:torso", false, false)),
    );
    assert_eq!(
        raised.borrow().as_slice(),
        [(ANNE.body_id, "hp.body".to_string(), Vec::new())]
    );
}

/// What a body crafted, placed and broke (base-lib-4, the engine's E16): a component
/// on the body hears each and says it again.
const TALLY: &str = "component Tally {
    event made(item: Item, count: int)
    event placed(block: Block)
    event broke(block: Block)

    on crafted(item: Item, count: int) {
        emit made(item, count: count)
    }

    on block_placed(block: Block) {
        emit placed(block)
    }

    on block_broken(block: Block) {
        emit broke(block)
    }
}
";

/// One `HostEvent::Entity` record of `variant`, its fields after the variant's index
/// written by `fields`, as the entity system takes a batch of one.
fn entity_batch(
    backend: &patina_manifold::Backend,
    variant: &str,
    fields: impl FnOnce(Bytes) -> Bytes,
) -> Vec<u8> {
    let s = &backend.bundle.schemas;
    let entity = s.variant("HostEvent", "Entity").unwrap().index as u64;
    let index = s.variant("EntityEvent", variant).unwrap().index as u64;
    let event = fields(Bytes::default().uint(index)).done();
    let mut out = Bytes::default()
        .uint(1)
        .uint(1)
        .uint(entity)
        .uint(event.len() as u64);
    out.0.extend_from_slice(&event);
    out.done()
}

/// A block edit by Anne's body: the space, the cell and the block value `value`.
fn edit_batch(backend: &patina_manifold::Backend, variant: &str, value: u64) -> Vec<u8> {
    entity_batch(backend, variant, |b| {
        let mut b = b.uint(ANNE.body).uint(ANNE.body_id);
        b.0.extend_from_slice(&[7; 16]);
        b.int(3).int(-64).int(12).uint(value)
    })
}

/// The block types' answers: value 41 is of type 5, `base:stone`.
fn stone(backend: &patina_manifold::Backend) -> impl FnOnce(&mut Scripted) {
    let t = Types::new(&backend.resolve);
    let v = backend.resolved.version.clone();
    let values = format!("manifold:world/block-values@{v}");
    let (tpo, _, _) = t
        .result_payload(&t.result_of(&values, "type-of").unwrap())
        .unwrap();
    let ret = t
        .result_of(&format!("manifold:entity/entity@{v}"), "asset-key")
        .unwrap();
    let (kpo, ok, _) = t.result_payload(&ret).unwrap();
    let (kopo, _) = t.option_payload(&ok.unwrap()).unwrap();
    move |h: &mut Scripted| {
        h.on("manifold:world/block-values#type-of", move |cx, args| {
            assert_eq!(args[0].i32(), 41, "the block's value");
            let rp = args[args.len() - 1].i32() as u32;
            cx.u8(rp, 0);
            cx.u32(rp + tpo, 5);
            Ok(vec![])
        });
        h.on("manifold:entity/entity#asset-key", move |cx, args| {
            let registry = cx.text(args[0], args[1]);
            assert_eq!((registry.as_str(), args[2].i32()), ("manifold:block", 5));
            let rp = args[args.len() - 1].i32() as u32;
            let at = cx.alloc(b"base:stone");
            cx.u8(rp, 0);
            cx.u8(rp + kpo, 1);
            cx.u32(rp + kpo + kopo, at);
            cx.u32(rp + kpo + kopo + 4, 10);
            Ok(vec![])
        });
    }
}

#[test]
fn a_body_hears_what_it_crafted() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tally.pta", TALLY)]));
    let batch = entity_batch(&backend, "Crafted", |b| {
        b.uint(ANNE.body)
            .uint(ANNE.body_id)
            .text("base:bread")
            .uint(3)
            .text("base:bread_from_wheat")
    });
    let raised = entity_system_of(&backend, &linked, &[(ANNE.body, "tally")], batch);
    assert_eq!(
        raised.borrow().as_slice(),
        [(
            ANNE.body_id,
            "tally.made".to_string(),
            Bytes::default().text("base:bread").int(3).done()
        )]
    );
}

#[test]
fn a_body_hears_the_blocks_it_placed_and_broke_by_their_type() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tally.pta", TALLY)]));
    for (variant, event) in [
        ("BlockPlaced", "tally.placed"),
        ("BlockBroken", "tally.broke"),
    ] {
        let raised = entity_system_with(
            &backend,
            &linked,
            &[(ANNE.body, "tally")],
            edit_batch(&backend, variant, 41),
            stone(&backend),
        );
        assert_eq!(
            raised.borrow().as_slice(),
            [(
                ANNE.body_id,
                event.to_string(),
                Bytes::default().text("base:stone").done()
            )],
            "{variant}"
        );
    }
}

#[test]
fn a_bodys_crafted_and_block_kinds_are_entity_kinds_past_32() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("tally.pta", TALLY)]));
    let decls = declared(&backend, &linked);
    let shift = if backend.bundle.description.features.get("host_kinds_wide") == Some(&true) {
        64
    } else {
        32
    };
    let entity = items(at(&decls, "script.handlers"))
        .iter()
        .find(|h| text(at(h, "system")) == "entity_events")
        .expect("the entity system")
        .clone();
    let kinds = match at(&entity, "kinds") {
        patina_host::Value::Uint(n) => u128::from(*n),
        patina_host::Value::Uint128(n) => *n,
        other => panic!("kinds: {other:?}"),
    };
    let bits = |name: &str| -> u32 {
        let (_, bit, _) = match name {
            "crafted" => backend.resolved.crafted_event,
            "block_placed" => backend.resolved.block_placed_event,
            _ => backend.resolved.block_broken_event,
        }
        .expect("the engine raises it");
        bit
    };
    assert_eq!(
        (bits("crafted"), bits("block_placed"), bits("block_broken")),
        (32, 33, 34)
    );
    assert_eq!(
        kinds >> shift,
        0b111 << 32,
        "crafted, placed and broken from bit {shift}: {kinds:#x}"
    );
}

/// The zones a body came into and went out of (Patina 1.0 item 657, the engine's
/// `zone_happenings`): a component on the body hears each by the zone's kind, with no
/// search of its own, and says it again.
const ZONES: &str = "component Zones {
    event came(zone: Archetype)
    event went(zone: Archetype)

    on zone_entered(zone: Archetype?) {
        if let z = zone { emit came(z) }
    }

    on zone_left(zone: Archetype?) {
        if let z = zone { emit went(z) }
    }
}
";

/// The engine's `ZoneEntered` or `ZoneLeft` record: Anne's body and the volume
/// (9, 90), of the archetype `kind` if it has one.
fn zone_batch(backend: &patina_manifold::Backend, variant: &str, kind: Option<&str>) -> Vec<u8> {
    entity_batch(backend, variant, |b| {
        let b = b.uint(ANNE.body).uint(ANNE.body_id).uint(9).uint(90);
        match kind {
            Some(k) => b.byte(1).text(k),
            None => b.byte(0),
        }
    })
}

#[test]
fn a_body_hears_the_zones_it_entered_and_left_by_their_kind() {
    let Some(backend) = backend() else { return };
    if backend.resolved.zone_entered_event.is_none() {
        return;
    }
    let linked = linked(build(&backend, &[("zones.pta", ZONES)]));
    for (variant, event) in [("ZoneEntered", "zones.came"), ("ZoneLeft", "zones.went")] {
        let raised = entity_system_of(
            &backend,
            &linked,
            &[(ANNE.body, "zones")],
            zone_batch(&backend, variant, Some("game:hill")),
        );
        assert_eq!(
            raised.borrow().as_slice(),
            [(
                ANNE.body_id,
                event.to_string(),
                Bytes::default().text("game:hill").done()
            )],
            "{variant}"
        );
        // A volume of no archetype has no kind: the handler hears `none`.
        let raised = entity_system_of(
            &backend,
            &linked,
            &[(ANNE.body, "zones")],
            zone_batch(&backend, variant, None),
        );
        assert_eq!(raised.borrow().as_slice(), [], "{variant}, no kind");
    }
}

#[test]
fn a_bodys_zone_kinds_are_entity_kinds_35_and_36() {
    let Some(backend) = backend() else { return };
    let (Some(entered), Some(left)) = (
        backend.resolved.zone_entered_event,
        backend.resolved.zone_left_event,
    ) else {
        return;
    };
    assert_eq!((entered.1, left.1), (35, 36));
    let linked = linked(build(&backend, &[("zones.pta", ZONES)]));
    let decls = declared(&backend, &linked);
    let shift = if backend.bundle.description.features.get("host_kinds_wide") == Some(&true) {
        64
    } else {
        32
    };
    let entity = items(at(&decls, "script.handlers"))
        .iter()
        .find(|h| text(at(h, "system")) == "entity_events")
        .expect("the entity system")
        .clone();
    let kinds = match at(&entity, "kinds") {
        patina_host::Value::Uint(n) => u128::from(*n),
        patina_host::Value::Uint128(n) => *n,
        other => panic!("kinds: {other:?}"),
    };
    assert_eq!(kinds >> shift, 0b11 << 35, "entered and left: {kinds:#x}");
}

// ---- base-quests' own questbook: rewards at a claim, auto_claim, reopen (Q5, Q7) ------

/// base-quests' questbook as the pack ships it, in one mod with the base scripts it
/// names (the purse, the stream, the party), as [`scripts`] has the example's.
fn base_scripts() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = [
        "questbook",
        "quests",
        "tasks",
        "progress",
        "rewards",
        "happenings",
    ]
    .iter()
    .map(|f| {
        (
            format!("base__{f}.pta"),
            read_base(&format!("base-quests/scripts/{f}.pta")),
        )
    })
    .collect();
    out.push((
        "base__coins.pta".into(),
        read_base("base-items/scripts/coins.pta"),
    ));
    out.push((
        "base__teams.pta".into(),
        read_base("base-teams/scripts/teams.pta"),
    ));
    out
}

/// A chapter of base's kind, checked at the build, with each kind of reward and the
/// options this section runs: what the build checks; the runs read [`base_chapter`]'s
/// bytes.
const BASE_CHAPTER: &str = "Chapter(
    id: \"game:harvest\",
    title: \"The First Harvest\",
    icon: \"game:wheat\",
    version: 1,
    quests: [
        (id: \"harvest\", title: \"Harvest\", at: (x: 0, y: 0), reopen: 1, auto_claim: true,
         tasks: [(id: \"seeds\", kind: Collect(item: \"base:wheat_seeds\"))],
         rewards: [(id: \"pick\", kind: Choice(of: [Items(item: \"base:bread\", count: 2),
                                                    Items(item: \"game:apple\")])),
                   (id: \"roll\", kind: LootReward(table: \"game:chest\")),
                   (id: \"gate\", kind: TeamUnlock(name: \"orchard_gate\"))]),
    ],
)
";

/// base-quests' questbook, built with [`BASE_CHAPTER`].
fn base_questbook(backend: &Arc<patina_manifold::Backend>) -> patina_manifold::Linked {
    let mut db = Db::new(Arc::clone(backend));
    let mut a = questbook_assets();
    a.add("loot_table", "game:chest");
    a.add("item", "game:apple");
    db.set_assets(a);
    for (path, text) in base_scripts() {
        db.set_file(&format!("scripts/{path}"), text);
    }
    db.set_data("data/quests/harvest.ron", BASE_CHAPTER.to_string());
    db.set_data(
        "scope_components/realm.ron",
        read("tests/mods/patina-quests/data/scope_components/realm.ron"),
    );
    linked(db.build(MOD, &Default::default()))
}

/// A reward as a chapter's bytes hold a trait's value: its struct's name, then its
/// fields.
#[derive(Clone)]
enum R {
    Items(&'static str, i64),
    Choice(Vec<R>),
    Loot(&'static str),
    Unlock(&'static str),
    /// base's `CoinReward(amount:)`: coins earned into the player's purse.
    Coins(i64),
    /// The test's `HolderNote(name:)`: given to the holder, it says so.
    Note(&'static str),
}

fn reward_bytes(b: Bytes, r: &R) -> Bytes {
    match r {
        R::Items(item, n) => b.text("Items").text(item).int(*n),
        R::Choice(of) => {
            let mut b = b.text("Choice").uint(of.len() as u64);
            for r in of {
                b = reward_bytes(b, r);
            }
            b
        }
        R::Loot(table) => b.text("LootReward").text(table),
        R::Unlock(name) => b.text("TeamUnlock").text(name),
        R::Coins(n) => b.text("CoinReward").int(*n),
        R::Note(name) => b.text("HolderNote").text(name),
    }
}

/// A quest of base's `Quest`: its `Collect` tasks (id, item, count) and `Kill` tasks
/// (id, creature, count), its rewards and its options: what it requires (all, and one
/// of), its `visible` (the case's place: 0 `always`, 1 `when_open`, 2 `when_done`),
/// `optional` and `repeat` (its `Every`'s period).
#[derive(Clone, Default)]
struct Bq {
    id: &'static str,
    tasks: Vec<(&'static str, &'static str, i64)>,
    kills: Vec<(&'static str, &'static str, i64)>,
    rewards: Vec<(&'static str, R)>,
    auto_claim: bool,
    reopen: Option<i64>,
    requires: Vec<&'static str>,
    requires_any: Vec<&'static str>,
    visible: u64,
    optional: bool,
    repeat: Option<&'static str>,
}

/// base's `Chapter` at `version`, as the engine's data stage freezes it: no `was`,
/// every quest at `(0, 0)`, not retired.
fn base_chapter(version: i64, quests: &[Bq]) -> Vec<u8> {
    let mut b = Bytes::default()
        .text("The First Harvest")
        .text("game:wheat")
        .int(0)
        .int(version)
        .uint(quests.len() as u64);
    for q in quests {
        b = b.text(q.id).uint(0).text(q.id).int(0).int(0);
        for list in [&q.requires, &q.requires_any] {
            b = b.uint(list.len() as u64);
            for r in list {
                b = b.text(r);
            }
        }
        b = b
            .uint(q.visible)
            .byte(u8::from(q.optional))
            .uint((q.tasks.len() + q.kills.len()) as u64);
        for (id, item, n) in &q.tasks {
            b = b.text(id).text("Collect").text(item).int(*n);
        }
        for (id, creature, n) in &q.kills {
            b = b.text(id).text("Kill").text(creature).int(*n);
        }
        b = b.uint(q.rewards.len() as u64);
        for (id, r) in &q.rewards {
            b = reward_bytes(b.text(id), r);
        }
        b = b.byte(u8::from(q.auto_claim));
        b = match q.reopen {
            None => b.byte(0),
            Some(v) => b.byte(1).int(v),
        };
        b = b.byte(0);
        b = match q.repeat {
            None => b.byte(0),
            Some(period) => b.byte(1).text(period),
        };
    }
    b.done()
}

/// A book read back: its open quests, counts (`<task>=<n>`), done quests, who may
/// claim and who has, each sorted.
#[derive(Debug, PartialEq)]
struct Book {
    open: Vec<String>,
    counts: Vec<String>,
    done: Vec<String>,
    eligible: Vec<String>,
    claimed: Vec<String>,
    /// base's picker rows (base-quests 0.4.3), after `claimed`: each done quest's
    /// `Choice` options, its full id, the option's place and its label. None in a book
    /// that has no such var.
    options: Vec<(String, i64, String)>,
    /// What the questbook screen lists of the quests not done (Q6), after `options`:
    /// each one's full id, `open` or `waiting`, and `optional` or empty.
    shown: Vec<(String, String, String)>,
    /// Each chapter's count, after `shown`: its key, its done quests that count and how
    /// many count.
    chapters: Vec<(String, i64, i64)>,
    /// A repeating quest's rounds a player hadn't claimed when it reset (Patina R8-5),
    /// after `chapters`: the quest's full id, the player's id and how many rounds.
    owed: Vec<(String, String, i64)>,
}

fn book_of(bytes: &[u8]) -> Book {
    fn uint(b: &[u8], at: &mut usize) -> u64 {
        let (mut n, mut shift) = (0u64, 0);
        loop {
            let x = b[*at];
            *at += 1;
            n |= u64::from(x & 0x7f) << shift;
            shift += 7;
            if x < 0x80 {
                return n;
            }
        }
    }
    fn int(b: &[u8], at: &mut usize) -> i64 {
        let n = uint(b, at);
        ((n >> 1) as i64) ^ -((n & 1) as i64)
    }
    fn text(b: &[u8], at: &mut usize) -> String {
        let n = uint(b, at) as usize;
        let s = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
        *at += n;
        s
    }
    fn keys(b: &[u8], at: &mut usize) -> Vec<String> {
        let mut out: Vec<String> = (0..uint(b, at))
            .map(|_| {
                let k = text(b, at);
                int(b, at);
                k
            })
            .collect();
        out.sort();
        out
    }
    let mut at = 0;
    let open = keys(bytes, &mut at);
    let mut counts: Vec<String> = (0..uint(bytes, &mut at))
        .map(|_| {
            let k = text(bytes, &mut at);
            let n = int(bytes, &mut at);
            text(bytes, &mut at);
            format!("{k}={n}")
        })
        .collect();
    counts.sort();
    let done = keys(bytes, &mut at);
    let eligible = keys(bytes, &mut at);
    let claimed = keys(bytes, &mut at);
    let mut options = Vec::new();
    if at < bytes.len() {
        for _ in 0..uint(bytes, &mut at) {
            let quest = text(bytes, &mut at);
            let choice = int(bytes, &mut at);
            options.push((quest, choice, text(bytes, &mut at)));
        }
    }
    let (mut shown, mut chapters) = (Vec::new(), Vec::new());
    if at < bytes.len() {
        for _ in 0..uint(bytes, &mut at) {
            let quest = text(bytes, &mut at);
            let state = text(bytes, &mut at);
            shown.push((quest, state, text(bytes, &mut at)));
        }
        for _ in 0..uint(bytes, &mut at) {
            let chapter = text(bytes, &mut at);
            let done = int(bytes, &mut at);
            chapters.push((chapter, done, int(bytes, &mut at)));
        }
    }
    let mut owed = Vec::new();
    if at < bytes.len() {
        for _ in 0..uint(bytes, &mut at) {
            let quest = text(bytes, &mut at);
            let player = text(bytes, &mut at);
            owed.push((quest, player, int(bytes, &mut at)));
        }
    }
    assert_eq!(at, bytes.len(), "the book read whole");
    Book {
        open,
        counts,
        done,
        eligible,
        claimed,
        options,
        shown,
        chapters,
        owed,
    }
}

/// What base's questbook runs against: `players` connected, in [`PARTY`] when
/// `party` holds them (members who may be away), the chapter `chapter`; the loot
/// tables each roll names, kept in `rolled`, each giving two stacks held as 50, 51.
struct BaseRig<'m> {
    world: Rc<RefCell<World>>,
    rolled: Rc<RefCell<Vec<String>>>,
    /// What `take-events` hands the world system next.
    batch: Rc<RefCell<Vec<u8>>>,
    run: Run<'m>,
}

fn base_rig<'m>(
    backend: &patina_manifold::Backend,
    linked: &'m patina_manifold::Linked,
    chapter: Vec<u8>,
    players: Vec<Player>,
    party: &[Player],
) -> BaseRig<'m> {
    let decls = declared(backend, linked);
    let mut handles: BTreeMap<u64, u64> = [(CARRIER.1, CARRIER.0), (PARTY.1, PARTY.0)].into();
    for p in &players {
        handles.insert(p.body_id, p.body);
    }
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter)],
        players: players.clone(),
        handles,
        ..World::default()
    }));
    if !party.is_empty() {
        let mut w = world.borrow_mut();
        w.teams
            .insert(PARTY.1, party.iter().map(|p| (p.high, p.low)).collect());
        for p in party {
            w.team_of
                .insert((p.high, p.low, "game:party".to_string()), PARTY.1);
        }
    }
    let mut h = Scripted::new();
    engine(&mut h, backend, Rc::clone(&world));
    let t = Types::new(&backend.resolve);
    let ret = t
        .result_of(
            &format!("manifold:item/amounts@{}", backend.resolved.version),
            "roll-loot",
        )
        .unwrap();
    let (lpo, _, _) = t.result_payload(&ret).unwrap();
    let rolled = Rc::new(RefCell::new(Vec::new()));
    let r = Rc::clone(&rolled);
    h.on("manifold:item/amounts#roll-loot", move |cx, args| {
        r.borrow_mut().push(cx.text(args[0], args[1]));
        let rp = args[args.len() - 1].i32() as u32;
        let held = cx.alloc(&[50, 0, 0, 0, 51, 0, 0, 0]);
        cx.u8(rp, 0);
        cx.u32(rp + lpo, held);
        cx.u32(rp + lpo + 4, 2);
        Ok(vec![])
    });
    // A rolled stack's kind and count, as the loop reads them: three petals each.
    let ret = t
        .result_of(
            &format!("manifold:item/amounts@{}", backend.resolved.version),
            "held-kind",
        )
        .unwrap();
    let (kpo, _, _) = t.result_payload(&ret).unwrap();
    h.on("manifold:item/amounts#held-kind", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let kind = cx.alloc(b"game:night_petal");
        cx.u8(rp, 0);
        cx.u32(rp + kpo, kind);
        cx.u32(rp + kpo + 4, 16);
        Ok(vec![])
    });
    let ret = t
        .result_of(
            &format!("manifold:item/amounts@{}", backend.resolved.version),
            "held-value",
        )
        .unwrap();
    let (vpo, _, _) = t.result_payload(&ret).unwrap();
    h.on("manifold:item/amounts#held-value", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + vpo, 3);
        Ok(vec![])
    });
    realm(&mut h, backend, Rc::new(RefCell::new(Vec::new())));
    let batch = Rc::new(RefCell::new(Vec::new()));
    let events = Rc::clone(&batch);
    h.on("manifold:core/host-events#take-events", move |cx, args| {
        let rp = args[args.len() - 1].i32() as u32;
        let bytes = events.borrow().clone();
        let at = cx.alloc(&bytes);
        cx.u32(rp, at);
        cx.u32(rp + 4, bytes.len() as u32);
        Ok(vec![])
    });
    h.on("manifold:core/host-events#handled", |_, _| Ok(vec![]));
    give(&mut h, &decls, CARRIER.0, "questbook");
    for p in &players {
        give(&mut h, &decls, p.body, "quest_progress");
    }
    if !party.is_empty() {
        give(&mut h, &decls, PARTY.0, "party");
    }
    BaseRig {
        world,
        rolled,
        batch,
        run: Run::new(linked, h),
    }
}

impl BaseRig<'_> {
    fn book(&mut self, entity: u64) -> Book {
        book_of(&progress(&mut self.run, entity))
    }

    /// `claim(quest, choice:)`: the quest's full id, then the choice, there.
    fn claim_choosing(&mut self, p: Player, quest: &str, choice: i64) {
        let bytes = Bytes::default().text(quest).byte(1).int(choice).done();
        const AT: u32 = 3 << 20;
        self.run.m.mem.ensure(AT + bytes.len() as u32 + 8);
        self.run.m.mem.write(AT, &bytes).unwrap();
        self.run
            .call(
                "patina.request.Questbook.claim",
                &[
                    Val::I32(1),
                    Val::I64(CARRIER.0 as i64),
                    Val::I64(CARRIER.1 as i64),
                    Val::I64(p.peer as i64),
                    Val::I64(p.high as i64),
                    Val::I64(p.low as i64),
                    Val::I32(AT as i32),
                    Val::I32(bytes.len() as i32),
                    Val::I32(0),
                ],
            )
            .unwrap();
        self.run.call("patina.rt.post", &[Val::I32(0)]).unwrap();
    }

    /// What `entity`'s `Unlocks` holds, by name; none when it has none.
    fn unlocks(&mut self, entity: u64) -> Option<Vec<u8>> {
        self.run
            .host()
            .parts
            .get(&(entity, part("unlocks--owner")))
            .cloned()
    }

    /// Writes and inserts to `entity`'s `Unlocks` so far.
    fn unlock_writes(&mut self, entity: u64) -> usize {
        self.run
            .host()
            .writes
            .iter()
            .filter(|w| w.entity == entity && w.type_id == part("unlocks--owner"))
            .count()
    }
}

const HARVEST: &str = "game:harvest/harvest";

/// Q5: a claim gives every reward or none. A `Choice` takes the option the claim
/// picked; a claim with no choice, or one that isn't there, gives nothing and marks
/// nothing, so the player claims again with one. `LootReward` rolls its table for
/// the claimer; `TeamUnlock` gives the holder (Anne alone: her own body) its name.
/// A second claim gives nothing.
#[test]
fn base_choice_loot_and_team_rewards_are_given_at_a_claim() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = Bq {
        id: "harvest",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        rewards: vec![
            (
                "pick",
                R::Choice(vec![R::Items("base:bread", 2), R::Items("game:apple", 1)]),
            ),
            ("roll", R::Loot("game:chest")),
            ("gate", R::Unlock("orchard_gate")),
        ],
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest]),
        vec![ANNE],
        &[],
    );
    let world = Rc::clone(&r.world);
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);

    // No choice, and one the Choice hasn't: refused whole.
    claim(&mut r.run, ANNE, HARVEST);
    r.claim_choosing(ANNE, HARVEST, 2);
    r.claim_choosing(ANNE, HARVEST, -1);
    assert!(world.borrow().minted.is_empty(), "nothing given");
    assert!(r.rolled.borrow().is_empty(), "no roll");
    assert!(r.book(ANNE.body).claimed.is_empty(), "nothing marked");
    assert_eq!(r.unlocks(ANNE.body), None);

    // The second option: the apple, the table's two stacks, and the gate, Anne's.
    r.claim_choosing(ANNE, HARVEST, 1);
    assert_eq!(
        world.borrow().minted,
        [("game:apple".to_string(), 1, "quest reward".to_string())]
    );
    assert_eq!(*r.rolled.borrow(), ["game:chest"]);
    assert_eq!(
        world.borrow().received,
        [
            (1, ANNE.high, ANNE.low),
            (50, ANNE.high, ANNE.low),
            (51, ANNE.high, ANNE.low)
        ]
    );
    assert_eq!(
        r.unlocks(ANNE.body),
        Some(Bytes::default().uint(1).text("orchard_gate").done())
    );
    assert_eq!(
        r.book(ANNE.body).claimed,
        [format!("{HARVEST}/{}", ANNE.id())]
    );

    // Once.
    r.claim_choosing(ANNE, HARVEST, 0);
    assert_eq!(world.borrow().minted.len(), 1);
    assert_eq!(r.rolled.borrow().len(), 1);
}

/// The questbook screen's picker (base-quests 0.4.3): a done quest whose rewards hold
/// a `Choice` lists each option in the book's synced `options`, its place (the claim's
/// `choice`) and its label, for the screen's buttons; a refused claim leaves them, and
/// Anne's claim, the last owed, takes them away. A quest without a choice lists none.
#[test]
fn base_a_choices_options_are_listed_until_its_players_have_claimed() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quests = [
        Bq {
            id: "harvest",
            tasks: vec![("seeds", "base:wheat_seeds", 1)],
            rewards: vec![
                ("roll", R::Loot("game:chest")),
                (
                    "pick",
                    R::Choice(vec![R::Items("base:bread", 2), R::Loot("game:chest")]),
                ),
            ],
            ..Bq::default()
        },
        Bq {
            id: "plain",
            tasks: vec![("seeds", "base:wheat_seeds", 1)],
            rewards: vec![("bread", R::Items("base:bread", 1))],
            ..Bq::default()
        },
    ];
    let mut r = base_rig(&backend, &linked, base_chapter(0, &quests), vec![ANNE], &[]);
    let world = Rc::clone(&r.world);
    assert!(r.book(ANNE.body).options.is_empty(), "nothing done yet");
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    let listed = vec![
        (HARVEST.to_string(), 0, "1. Items".to_string()),
        (HARVEST.to_string(), 1, "2. LootReward".to_string()),
    ];
    let book = r.book(ANNE.body);
    assert_eq!(book.done.len(), 2, "{:?}", book.done);
    assert_eq!(
        book.options, listed,
        "the choice's options, the plain quest none"
    );

    claim(&mut r.run, ANNE, HARVEST);
    assert_eq!(r.book(ANNE.body).options, listed, "refused: still listed");

    r.claim_choosing(ANNE, HARVEST, 0);
    let book = r.book(ANNE.body);
    assert_eq!(book.claimed, [format!("{HARVEST}/{}", ANNE.id())]);
    assert!(
        book.options.is_empty(),
        "claimed by all it was owed to: {:?}",
        book.options
    );
}

/// Q5: a team reward is given once, to the holder: Anne's claim from her party's book
/// unlocks the gate on the party's team, not on her; Cara's claim gives him his own
/// bread and the party nothing more.
#[test]
fn base_a_team_reward_is_given_once_to_the_partys_team() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = Bq {
        id: "harvest",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        rewards: vec![
            ("bread", R::Items("base:bread", 1)),
            ("gate", R::Unlock("orchard_gate")),
        ],
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest]),
        vec![ANNE, CARA],
        &[ANNE, CARA],
    );
    let world = Rc::clone(&r.world);
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    let book = r.book(PARTY.0);
    assert_eq!(book.done, [HARVEST]);
    let mut both = vec![
        format!("{HARVEST}/{}", ANNE.id()),
        format!("{HARVEST}/{}", CARA.id()),
    ];
    both.sort();
    assert_eq!(book.eligible, both);

    claim(&mut r.run, ANNE, HARVEST);
    assert_eq!(world.borrow().minted.len(), 1);
    assert_eq!(
        r.unlocks(PARTY.0),
        Some(Bytes::default().uint(1).text("orchard_gate").done()),
        "the party's team holds the unlock"
    );
    assert_eq!(r.unlocks(ANNE.body), None, "not Anne");
    let writes = r.unlock_writes(PARTY.0);

    claim(&mut r.run, CARA, HARVEST);
    assert_eq!(world.borrow().minted.len(), 2, "Cara's own bread");
    assert_eq!(
        world.borrow().received.last(),
        Some(&(2, CARA.high, CARA.low))
    );
    assert_eq!(
        r.unlock_writes(PARTY.0),
        writes,
        "the team reward isn't given again"
    );
    assert_eq!(r.book(PARTY.0).claimed, both);
}

/// Q5: `auto_claim: true` gives a quest's rewards when it completes, to its eligible
/// players online, as their claims would: Anne is given her bread and her claim is
/// marked in the party's book and her own; Cara, a member away, is eligible and
/// claims later. A quest whose rewards want a choice waits for the claim.
#[test]
fn base_auto_claim_gives_at_once_to_the_eligible_online() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let daily = Bq {
        id: "daily",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        rewards: vec![("bread", R::Items("base:bread", 3))],
        auto_claim: true,
        ..Bq::default()
    };
    let pick = Bq {
        id: "pick",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        rewards: vec![(
            "pick",
            R::Choice(vec![R::Items("game:apple", 1), R::Items("base:bread", 1)]),
        )],
        auto_claim: true,
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[daily, pick]),
        vec![ANNE],
        &[ANNE, CARA],
    );
    let world = Rc::clone(&r.world);
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    let (daily, pick) = ("game:harvest/daily", "game:harvest/pick");
    let anne = format!("{daily}/{}", ANNE.id());
    let book = r.book(PARTY.0);
    assert_eq!(book.done, [daily, pick]);
    assert_eq!(
        world.borrow().minted,
        [("base:bread".to_string(), 3, "quest reward".to_string())],
        "the daily's bread, at once; the pick waits"
    );
    assert_eq!(
        book.claimed,
        std::slice::from_ref(&anne),
        "Anne's, not Cara's"
    );
    assert!(
        book.eligible.contains(&format!("{daily}/{}", CARA.id())),
        "Cara may still claim"
    );
    assert_eq!(
        r.book(ANNE.body).claimed,
        [anne],
        "kept in her own book too"
    );

    // The pick, claimed with a choice.
    r.claim_choosing(ANNE, pick, 0);
    assert_eq!(world.borrow().minted.len(), 2);
    assert_eq!(world.borrow().minted[1].0, "game:apple");
    // A later happening gives nothing more.
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    assert_eq!(world.borrow().minted.len(), 2);
}

/// Q7: a quest marked `reopen: 1` opens again once in a book that completed it
/// before the chapter's version 1: done no more, opened as any quest opens (crediting
/// what Anne holds), its added task to do. Who may claim and who has stay, so the
/// reward isn't given twice. Another edit at version 1 leaves it done.
#[test]
fn base_reopen_opens_a_done_quest_once_for_its_version() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let before = Bq {
        id: "harvest",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        rewards: vec![("bread", R::Items("base:bread", 1))],
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, std::slice::from_ref(&before)),
        vec![ANNE],
        &[],
    );
    let world = Rc::clone(&r.world);
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    claim(&mut r.run, ANNE, HARVEST);
    assert_eq!(world.borrow().minted.len(), 1);
    let claimed = r.book(ANNE.body).claimed;

    // Release 1: an added task, and the quest reopened for it.
    let after = Bq {
        tasks: vec![
            ("seeds", "base:wheat_seeds", 1),
            ("petals", "game:night_petal", 2),
        ],
        reopen: Some(1),
        ..before.clone()
    };
    let edit_to = |world: &Rc<RefCell<World>>, version: i64, q: &Bq| {
        let mut w = world.borrow_mut();
        w.chapters = vec![(
            "game:harvest".into(),
            base_chapter(version, std::slice::from_ref(q)),
        )];
        w.revision += 1;
    };
    edit_to(&world, 1, &after);
    nudge(&mut r.run, &world);
    let book = r.book(ANNE.body);
    assert_eq!(book.open, [HARVEST], "{book:?}");
    assert!(book.done.is_empty(), "{book:?}");
    assert_eq!(
        book.counts,
        [format!("{HARVEST}/seeds=1")],
        "credited with the seed Anne holds"
    );
    assert_eq!(book.claimed, claimed, "her claim stays");

    // The petals: done again, and her claim gives nothing twice.
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("game:night_petal", 2),
    );
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);
    claim(&mut r.run, ANNE, HARVEST);
    assert_eq!(world.borrow().minted.len(), 1);

    // Another edit at version 1: once per book, so it stays done.
    edit_to(&world, 1, &after);
    nudge(&mut r.run, &world);
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);
    // Version 2 without a mark for it: still done.
    edit_to(&world, 2, &after);
    nudge(&mut r.run, &world);
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);
}

/// Q7: a book's first look follows the versions it finds. Anne completes the quest
/// at release 1, then founds a party: its new book adopts her progress and, looking
/// for the first time, leaves the quest done, though it never followed a version
/// before 1.
#[test]
fn base_reopen_leaves_a_book_new_to_the_version_alone() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = Bq {
        id: "harvest",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        reopen: Some(1),
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(1, std::slice::from_ref(&quest)),
        vec![ANNE],
        &[],
    );
    let world = Rc::clone(&r.world);
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);
    // The seed is spent: a quest opened again now would wait for another.
    {
        let mut w = world.borrow_mut();
        w.bags.clear();
        w.teams.insert(PARTY.1, vec![(ANNE.high, ANNE.low)]);
        w.team_of
            .insert((ANNE.high, ANNE.low, "game:party".into()), PARTY.1);
    }
    let decls = declared(&backend, &linked);
    give(r.run.host(), &decls, PARTY.0, "party");
    *r.batch.borrow_mut() = joined_batch(&backend, PARTY.1, ANNE);
    world_system(&mut r.run);
    assert_eq!(r.book(PARTY.0).done, [HARVEST], "the party's book, adopted");
    assert!(r.book(PARTY.0).open.is_empty());
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);
}

// ---- decision proofs, round 6 (r6/proofs-2) -------------------------------------

/// Opening [Q3]: after it opens, a quest counts only happenings after that. The golem
/// Anne kills before Night Gardener opens isn't counted for it (a kill is nothing she
/// holds, so no credit brings it in); the one after is.
#[test]
fn a_quest_counts_only_happenings_after_it_opened() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let (world, mut run) = alone(&backend, &linked, &decls);
    arrive(&mut run, &world, &backend);
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    let first = format!("{FIRST}/{}", ANNE.id());
    let opened = |tally: &[(&str, i64, &str)]| {
        let want = rows(Bytes::default(), &[(NEXT, 3)]);
        let want = tallies(want, tally);
        let want = rows(want, &[(FIRST, 1_000)]);
        let want = rows(want, &[(first.as_str(), 1_000)]);
        rows(want, &[]).done()
    };
    assert_eq!(
        progress(&mut run, ANNE.body),
        opened(&[]),
        "the golem killed before it opened isn't counted"
    );
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    assert_eq!(
        progress(&mut run, ANNE.body),
        opened(&[("game:harvest/night_gardener/golem", 1, "Kill")]),
        "the one after it opened is"
    );
}

/// Rewards [Q5]: a `CoinReward` claimed by a player without a purse fails the claim
/// in the engine's words (the experience's setup error), so nothing of it is kept.
#[test]
fn a_coins_reward_for_a_player_without_a_purse_fails_the_claim() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [(ANNE.body_id, ANNE.body), (CARRIER.1, CARRIER.0)].into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    let raised = Rc::new(RefCell::new(Vec::new()));
    realm(&mut h, &backend, Rc::clone(&raised));
    let mut run = Run::new(&linked, h);
    let next = "game:harvest/night_gardener";
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 16));
    happened(&mut run, &world, ANNE, Seen::Picked("game:night_petal", 8));
    happened(&mut run, &world, ANNE, Seen::Killed("frostcraft:ice_golem"));
    assert!(run.host().failing.is_empty(), "{:?}", run.host().failing);
    // The claim's run fails at the reward's line (`to.CoinPurse` of a player who has
    // none), so the engine applies nothing it did and reports it at that line.
    let bytes = Bytes::default().text(next).done();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    let failed = run.call(
        "patina.request.Questbook.claim",
        &[
            Val::I32(1),
            Val::I64(CARRIER.0 as i64),
            Val::I64(CARRIER.1 as i64),
            Val::I64(ANNE.peer as i64),
            Val::I64(ANNE.high as i64),
            Val::I64(ANNE.low as i64),
            Val::I32(AT as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(0),
        ],
    );
    let reward = read("examples/scripts/11-questbook/rewards.pta")
        .lines()
        .position(|l| l.contains("to.CoinPurse.earn"))
        .unwrap() as u32
        + 1;
    assert!(
        matches!(failed, Err(patina_interp::Trap::Unreachable { line }) if line == reward),
        "the claim fails at the reward's line {reward}: {failed:?}"
    );
    assert!(world.borrow().put.is_empty(), "{:?}", world.borrow().put);
}

/// Progress [Q4]: changing `shared_by` mid-world loses nothing. Anne's party's
/// progress stays on its team while the questbook keeps each player's own, and
/// Anne's own, kept untouched meanwhile, is hers again.
#[test]
fn changing_shared_by_mid_world_loses_nothing() {
    let Some(backend) = backend() else { return };
    let linked = questbook(&backend);
    let decls = declared(&backend, &linked);
    let world = Rc::new(RefCell::new(World {
        now_ms: 1_000,
        revision: 3,
        chapters: vec![("game:harvest".into(), chapter_bytes())],
        players: vec![ANNE],
        handles: [
            (ANNE.body_id, ANNE.body),
            (CARRIER.1, CARRIER.0),
            (PARTY.1, PARTY.0),
        ]
        .into(),
        teams: [(PARTY.1, vec![(ANNE.high, ANNE.low), (BOB.high, BOB.low)])].into(),
        team_of: [((ANNE.high, ANNE.low, "game:party".to_string()), PARTY.1)].into(),
        ..World::default()
    }));
    let mut h = Scripted::new();
    engine(&mut h, &backend, Rc::clone(&world));
    give(&mut h, &decls, CARRIER.0, "questbook");
    give(&mut h, &decls, ANNE.body, "quest_progress");
    give(&mut h, &decls, PARTY.0, "party");
    let mut run = Run::new(&linked, h);
    let settings = part("questbook--settings");
    let party = run.host().parts[&(CARRIER.0, settings)].clone();

    // Shared by the party: the seeds are the party's.
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 10));
    let party_then = progress(&mut run, PARTY.0);
    let anne_then = progress(&mut run, ANNE.body);
    assert_ne!(party_then, anne_then);

    // Everyone on their own: Anne's own book counts, the party's is kept as it was.
    run.host()
        .parts
        .insert((CARRIER.0, settings), Bytes::default().byte(0).done());
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 3));
    assert_eq!(progress(&mut run, PARTY.0), party_then, "the party's kept");
    let anne_alone = progress(&mut run, ANNE.body);
    assert_ne!(anne_alone, anne_then, "Anne's own counted");

    // Shared again: the party's carries on from where it was, Anne's own kept.
    run.host().parts.insert((CARRIER.0, settings), party);
    happened(&mut run, &world, ANNE, Seen::Picked("base:wheat_seeds", 6));
    assert_eq!(progress(&mut run, ANNE.body), anne_alone, "Anne's own kept");
    let first = "game:harvest/first_seeds";
    let next = "game:harvest/night_gardener";
    let anne = format!("{first}/{}", ANNE.id());
    let bob = format!("{first}/{}", BOB.id());
    // 10 then 6: the party's sixteen complete its first quest.
    let want = rows(Bytes::default(), &[(next, 3)]);
    let want = rows(want, &[]);
    let want = rows(want, &[(first, 1_000)]);
    let want = rows(want, &[(anne.as_str(), 1_000), (bob.as_str(), 1_000)]);
    let want = rows(want, &[]).done();
    assert_eq!(progress(&mut run, PARTY.0), want);
}

/// The stream's zones [Patina 1.0 item 657]: base-quests' `Visit(zone:, count:)` names a
/// zone by its archetype, and counts the entries of a zone of that archetype only.
#[test]
fn base_a_visit_counts_entering_a_zone_of_its_archetype() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    // One quest of one `Visit` task: twice into a well.
    let chapter = Bytes::default()
        .text("The First Harvest")
        .text("game:wheat")
        .int(0)
        .int(0)
        .uint(1)
        .text("wells")
        .uint(0)
        .text("wells")
        .int(0)
        .int(0)
        .uint(0)
        .uint(0)
        .uint(0)
        .byte(0)
        .uint(1)
        .text("visits")
        .text("Visit")
        .text("game:well")
        .int(2)
        .uint(0)
        .byte(0)
        .byte(0)
        .byte(0)
        // Its repeat: none.
        .byte(0)
        .done();
    let mut r = base_rig(&backend, &linked, chapter, vec![ANNE], &[]);
    let world = Rc::clone(&r.world);
    let wells = "game:harvest/wells";
    happened(&mut r.run, &world, ANNE, Seen::Entered("game:well", 1));
    assert_eq!(r.book(ANNE.body).open, [wells]);
    assert_eq!(r.book(ANNE.body).counts, [format!("{wells}/visits=1")]);
    // A zone of another archetype counts nothing.
    happened(&mut r.run, &world, ANNE, Seen::Entered("game:mill", 1));
    assert_eq!(r.book(ANNE.body).counts, [format!("{wells}/visits=1")]);
    happened(&mut r.run, &world, ANNE, Seen::Entered("game:well", 1));
    assert_eq!(r.book(ANNE.body).done, [wells]);
}

// ---- base-quests 0.4.4: a purse on every player, visibility, optional, repeat ------

/// `claim(quest)` from `p`'s client, its run's answer as it is: a run that fails is
/// the engine's to report, at its line.
fn try_claim(run: &mut Run<'_>, p: Player, quest: &str) -> Result<Vec<Val>, patina_interp::Trap> {
    let bytes = Bytes::default().text(quest).done();
    const AT: u32 = 3 << 20;
    run.m.mem.ensure(AT + bytes.len() as u32 + 8);
    run.m.mem.write(AT, &bytes).unwrap();
    run.call(
        "patina.request.Questbook.claim",
        &[
            Val::I32(1),
            Val::I64(CARRIER.0 as i64),
            Val::I64(CARRIER.1 as i64),
            Val::I64(p.peer as i64),
            Val::I64(p.high as i64),
            Val::I64(p.low as i64),
            Val::I32(AT as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(0),
        ],
    )
}

/// The line, from 1, of base-quests' file `file` that holds `text`.
fn base_line(file: &str, text: &str) -> u32 {
    read_base(&format!("base-quests/scripts/{file}"))
        .lines()
        .position(|l| l.contains(text))
        .unwrap_or_else(|| panic!("`{text}` in {file}")) as u32
        + 1
}

/// Q37 (the owner's decision, 2026-12-05): base-quests' `CoinReward` reaches the purse
/// every player carries (base-quests' patch puts base-items' there), with no check of
/// its own: a player without one fails the claim at the reward's line, so nothing of
/// it is given and it isn't marked; with one, the coins are earned into it.
#[test]
fn base_a_coin_reward_for_a_player_without_a_purse_fails_the_claim() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = Bq {
        id: "harvest",
        tasks: vec![("seeds", "base:wheat_seeds", 1)],
        rewards: vec![("coins", R::Coins(5)), ("bread", R::Items("base:bread", 1))],
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest]),
        vec![ANNE],
        &[],
    );
    let world = Rc::clone(&r.world);
    happened(
        &mut r.run,
        &world,
        ANNE,
        Seen::Picked("base:wheat_seeds", 1),
    );
    assert_eq!(r.book(ANNE.body).done, [HARVEST]);
    let failed = try_claim(&mut r.run, ANNE, HARVEST);
    let line = base_line("rewards.pta", "to.CoinPurse.earn(amount");
    assert!(
        matches!(failed, Err(patina_interp::Trap::Unreachable { line: at }) if at == line),
        "the claim fails at the reward's line {line}: {failed:?}"
    );
    assert!(world.borrow().coined.is_empty(), "no coins");
    assert!(world.borrow().minted.is_empty(), "nor the bread after them");

    // With a purse, as every player's body has it: the coins, then the bread.
    let decls = declared(&backend, &linked);
    give(r.run.host(), &decls, ANNE.body, "coin_purse");
    claim(&mut r.run, ANNE, HARVEST);
    assert_eq!(
        world.borrow().coined,
        [("game:coins".to_string(), 5, "quest reward".to_string())]
    );
    assert_eq!(world.borrow().minted.len(), 1);
    assert_eq!(
        r.book(ANNE.body).claimed,
        [format!("{HARVEST}/{}", ANNE.id())]
    );
}

const PREY: &str = "game:prey";

/// Q6, `visible` and `optional` at run time: the book lists for the questbook screen
/// each quest not done that its `visible` shows, and counts each chapter without its
/// optional quests. `a` (always) is open; `b` (always) waits on `a` and is listed so;
/// `c` (when_open) waits on `a` unlisted; `d` (when_done) is open but a secret; `e` is
/// optional. A kill completes `a` and `d`: `d` is now with the done, `b` and `c` open.
/// A second completes `b` and `c`, and the chapter's four that count are done though
/// `e` isn't.
#[test]
fn base_visible_quests_are_listed_and_optional_ones_not_counted() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let kill = vec![("kill", PREY, 1)];
    let q = |id, requires: Vec<&'static str>, visible, optional| Bq {
        id,
        kills: if optional { vec![] } else { kill.clone() },
        tasks: if optional {
            vec![("apple", "game:apple", 1)]
        } else {
            vec![]
        },
        requires,
        visible,
        optional,
        ..Bq::default()
    };
    let quests = [
        q("a", vec![], 0, false),
        q("b", vec!["a"], 0, false),
        q("c", vec!["a"], 1, false),
        q("d", vec![], 2, false),
        q("e", vec![], 0, true),
    ];
    let mut r = base_rig(&backend, &linked, base_chapter(0, &quests), vec![ANNE], &[]);
    let world = Rc::clone(&r.world);
    let id = |q: &str| format!("game:harvest/{q}");
    let row = |q: &str, state: &str, note: &str| (id(q), state.to_string(), note.to_string());
    let chapter = |done| vec![("game:harvest".to_string(), done, 4)];
    nudge(&mut r.run, &world);
    let book = r.book(ANNE.body);
    assert_eq!(
        book.open,
        [id("a"), id("e")],
        "d is open, a secret kept off Anne's machine (R8-6)"
    );
    assert_eq!(
        book.shown,
        [
            row("a", "open", ""),
            row("b", "waiting", ""),
            row("e", "open", "optional")
        ],
        "c waits unlisted, and d is a secret while open"
    );
    assert_eq!(book.chapters, chapter(0));

    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    let book = r.book(ANNE.body);
    assert_eq!(book.done, [id("a"), id("d")]);
    assert_eq!(
        book.shown,
        [
            row("b", "open", ""),
            row("c", "open", ""),
            row("e", "open", "optional")
        ]
    );
    assert_eq!(book.chapters, chapter(2));

    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    let book = r.book(ANNE.body);
    assert_eq!(book.shown, [row("e", "open", "optional")]);
    assert_eq!(book.chapters, chapter(4), "done without the optional `e`");
}

/// Q6, `repeat: Every(...)` on real time (the engine's clock, `now()`): `daily`, done
/// and claimed at 1 s, is still done a moment before its hour is up. At the hour the
/// book's next look resets it: open again (listed so), who may claim it and who has
/// gone with the round, so a claim gives nothing until Anne does it again, and then
/// gives again. A period that is no time is the build's error now (R8-5,
/// `quests_options`); `zero`, of no length, never resets.
#[test]
fn base_a_repeating_quest_resets_on_real_time_and_is_claimed_again() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = |id, period| Bq {
        id,
        kills: vec![("kill", PREY, 1)],
        rewards: vec![("bread", R::Items("base:bread", 1))],
        repeat: Some(period),
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest("daily", "1h"), quest("zero", "0s")]),
        vec![ANNE],
        &[],
    );
    let world = Rc::clone(&r.world);
    let daily = "game:harvest/daily";
    let odd = "game:harvest/zero";
    let claim_key = format!("{daily}/{}", ANNE.id());
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    claim(&mut r.run, ANNE, daily);
    let book = r.book(ANNE.body);
    assert_eq!(book.done, [daily, odd]);
    assert_eq!(book.claimed, std::slice::from_ref(&claim_key));
    assert_eq!(world.borrow().minted.len(), 1);

    // A moment before the hour: still done.
    world.borrow_mut().now_ms = 1_000 + 3_600_000 - 1;
    nudge(&mut r.run, &world);
    assert_eq!(r.book(ANNE.body).done, [daily, odd]);

    // The hour: done no more, open again, its round's claims gone.
    world.borrow_mut().now_ms = 1_000 + 3_600_000;
    nudge(&mut r.run, &world);
    let book = r.book(ANNE.body);
    assert_eq!(book.open, [daily]);
    assert_eq!(book.done, [odd], "a period of no length: zero stays done");
    assert!(book.claimed.is_empty(), "{book:?}");
    assert!(
        book.eligible.iter().all(|k| !k.starts_with(daily)),
        "{book:?}"
    );
    assert_eq!(
        book.shown,
        [(daily.to_string(), "open".to_string(), String::new())]
    );
    claim(&mut r.run, ANNE, daily);
    assert_eq!(world.borrow().minted.len(), 1, "not done: nothing to claim");

    // Done again, and claimed again.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    claim(&mut r.run, ANNE, daily);
    let book = r.book(ANNE.body);
    assert_eq!(book.done, [daily, odd]);
    assert_eq!(book.claimed, [claim_key]);
    assert_eq!(world.borrow().minted.len(), 2);
}

/// R8-5 (the owner's decision, 2026-12-05): a repeating quest's round a player hadn't
/// claimed when it reset stays theirs, one claim a round. Anne does `daily` and claims
/// nothing; it resets on the hour and she is owed that round, listed so; she does it
/// again and lets it reset again, owed two; done a third time, her claims take the two
/// rounds owed first, oldest first, then the round done now, each giving its bread, and
/// a fourth gives nothing.
#[test]
fn base_a_rounds_unclaimed_rewards_stay_claimable_after_it_resets() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = Bq {
        id: "daily",
        kills: vec![("kill", PREY, 1)],
        rewards: vec![("bread", R::Items("base:bread", 1))],
        repeat: Some("1h"),
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest]),
        vec![ANNE],
        &[],
    );
    let world = Rc::clone(&r.world);
    let daily = "game:harvest/daily";
    let owed = |n: i64| vec![(daily.to_string(), ANNE.id(), n)];
    let hour = 3_600_000;
    let at = |world: &Rc<RefCell<World>>, ms: i64| world.borrow_mut().now_ms = ms;

    // Round 1, done at 1 s and not claimed; it resets at the hour, and is owed.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    assert_eq!(r.book(ANNE.body).done, [daily]);
    at(&world, 1_000 + hour);
    nudge(&mut r.run, &world);
    let book = r.book(ANNE.body);
    assert_eq!(book.open, [daily], "open again: {book:?}");
    assert!(book.done.is_empty() && book.eligible.is_empty(), "{book:?}");
    assert_eq!(book.owed, owed(1), "her round 1 stays hers");

    // Round 2, done and left to reset too: two owed.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    at(&world, 1_000 + 3 * hour);
    nudge(&mut r.run, &world);
    assert_eq!(r.book(ANNE.body).owed, owed(2));

    // Round 3, done now: the two owed first, then this one.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    assert_eq!(r.book(ANNE.body).done, [daily]);
    claim(&mut r.run, ANNE, daily);
    assert_eq!(world.borrow().minted.len(), 1);
    let book = r.book(ANNE.body);
    assert_eq!(book.owed, owed(1), "the oldest round's claim");
    assert!(book.claimed.is_empty(), "round 3 still to claim: {book:?}");
    claim(&mut r.run, ANNE, daily);
    assert_eq!(world.borrow().minted.len(), 2);
    assert!(r.book(ANNE.body).owed.is_empty(), "every round owed claimed");
    claim(&mut r.run, ANNE, daily);
    assert_eq!(world.borrow().minted.len(), 3, "round 3's own claim");
    assert_eq!(
        r.book(ANNE.body).claimed,
        [format!("{daily}/{}", ANNE.id())]
    );
    claim(&mut r.run, ANNE, daily);
    assert_eq!(world.borrow().minted.len(), 3, "nothing more");
}

/// A reward kind of the test's, beside base's: given to the holder, it says so
/// (`print.warn`), so each giving is seen.
const HOLDER_NOTE: &str = "pub struct HolderNote: QuestReward {
    name: string

    fn give(to: Player, choice: int?) acts {}

    fn give_holder(holder: Holder) acts {
        print.warn(\"holder given {name}\")
    }
}
";

/// R8-5: a round's rewards for the holder (`give_holder`) are given once a round, at
/// its first claim, also when that claim comes after the quest reset. Anne and Cara's
/// party does `daily`; Anne claims round 1 (its holder's reward given), Cara doesn't.
/// It resets, Cara owing round 1, whose holder's reward a claim gave. Round 2: nobody
/// claims, and it resets, Anne and Cara each owing it and its holder's reward owed
/// too. Cara's two claims (round 1, then round 2) give it once; Anne's claim of round
/// 2 gives it no more. Round 3's own claim from the party's book gives its own.
#[test]
fn base_a_rounds_holder_rewards_are_given_once_at_its_first_claim_after_a_reset() {
    let Some(backend) = backend() else { return };
    let mut db = Db::new(Arc::clone(&backend));
    let mut a = questbook_assets();
    a.add("loot_table", "game:chest");
    a.add("item", "game:apple");
    db.set_assets(a);
    for (path, text) in base_scripts() {
        db.set_file(&format!("scripts/{path}"), text);
    }
    db.set_file("scripts/note.pta", HOLDER_NOTE.to_string());
    db.set_data("data/quests/harvest.ron", BASE_CHAPTER.to_string());
    db.set_data(
        "scope_components/realm.ron",
        read("tests/mods/patina-quests/data/scope_components/realm.ron"),
    );
    let linked = linked(db.build(MOD, &Default::default()));
    let quest = Bq {
        id: "daily",
        kills: vec![("kill", PREY, 1)],
        rewards: vec![("note", R::Note("gate"))],
        repeat: Some("1h"),
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest]),
        vec![ANNE, CARA],
        &[ANNE, CARA],
    );
    let world = Rc::clone(&r.world);
    let daily = "game:harvest/daily";
    let given = |world: &Rc<RefCell<World>>| {
        world
            .borrow()
            .warnings
            .iter()
            .filter(|w| w.contains("holder given gate"))
            .count()
    };
    let hour = 3_600_000;

    // Round 1: Anne's claim gives the holder's reward; Cara leaves hers.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    claim(&mut r.run, ANNE, daily);
    assert_eq!(given(&world), 1);
    world.borrow_mut().now_ms = 1_000 + hour;
    nudge(&mut r.run, &world);
    assert_eq!(
        r.book(PARTY.0).owed,
        [(daily.to_string(), CARA.id(), 1)],
        "Cara owes round 1"
    );

    // Round 2, claimed by nobody, resets: both owe it, and the holder's reward with it.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    world.borrow_mut().now_ms = 1_000 + 3 * hour;
    nudge(&mut r.run, &world);
    let mut owed = vec![
        (daily.to_string(), ANNE.id(), 1),
        (daily.to_string(), CARA.id(), 2),
    ];
    owed.sort();
    let mut book_owed = r.book(PARTY.0).owed;
    book_owed.sort();
    assert_eq!(book_owed, owed);

    claim(&mut r.run, CARA, daily);
    claim(&mut r.run, CARA, daily);
    assert_eq!(given(&world), 2, "round 2's holder's reward, once");
    claim(&mut r.run, ANNE, daily);
    assert_eq!(given(&world), 2, "not again for Anne's claim of round 2");
    assert!(r.book(PARTY.0).owed.is_empty());

    // Round 3, done now: Anne's claim of round 1, recorded in her own book too, doesn't
    // refuse her this round's (the record counts where her own book made her
    // eligible), and its first claim gives the holder's reward.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    claim(&mut r.run, ANNE, daily);
    assert_eq!(given(&world), 3, "round 3's holder's reward");
    assert_eq!(
        r.book(PARTY.0).claimed,
        [format!("{daily}/{}", ANNE.id())]
    );
}

/// R8-6 (the owner's decision, 2026-12-05): a secret quest's id doesn't reach the
/// player's machine until it is done. `s` (`when_done`) and `a` both open at once and
/// each takes two kills: after one, Anne's synced book has `a` open and counted, and
/// nothing of `s`, which the server counts all the same; the second completes both,
/// and `s` is with the done, revealed. An edit that makes `s` shown (`always`) while it
/// is open puts it, and its count, on her machine at the next look.
#[test]
fn base_a_secrets_id_stays_off_the_players_machine_until_it_is_done() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let q = |id, visible| Bq {
        id,
        kills: vec![("kill", PREY, 2)],
        visible,
        ..Bq::default()
    };
    let quests = [q("a", 0), q("s", 2)];
    let mut r = base_rig(&backend, &linked, base_chapter(0, &quests), vec![ANNE], &[]);
    let world = Rc::clone(&r.world);
    let a = "game:harvest/a";
    let secret = "game:harvest/s";
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    let book = r.book(ANNE.body);
    assert_eq!(book.open, [a]);
    assert_eq!(book.counts, [format!("{a}/kill=1")]);
    let synced = progress(&mut r.run, ANNE.body);
    assert!(
        !String::from_utf8_lossy(&synced).contains("harvest/s"),
        "the secret's id is nowhere in what reaches Anne's machine"
    );

    // An edit shows `s` while it is open: its row and count reach her machine.
    {
        let mut w = world.borrow_mut();
        w.chapters = vec![(
            "game:harvest".into(),
            base_chapter(0, &[q("a", 0), q("s", 0)]),
        )];
        w.revision += 1;
    }
    nudge(&mut r.run, &world);
    let book = r.book(ANNE.body);
    assert_eq!(book.open, [a, secret]);
    assert_eq!(
        book.counts,
        [format!("{a}/kill=1"), format!("{secret}/kill=1")],
        "counted while it was a secret"
    );
    // And a secret again: off her machine once more, still counted.
    {
        let mut w = world.borrow_mut();
        w.chapters = vec![("game:harvest".into(), base_chapter(0, &quests))];
        w.revision += 1;
    }
    nudge(&mut r.run, &world);
    assert_eq!(r.book(ANNE.body).open, [a]);

    // The second kill completes both: the secret is done, so revealed.
    happened(&mut r.run, &world, ANNE, Seen::Killed(PREY));
    let book = r.book(ANNE.body);
    assert_eq!(book.done, [a, secret]);
    assert!(book.open.is_empty() && book.counts.is_empty(), "{book:?}");
}

/// R8-5: a data file's time is checked at the build; a data pack no build checked can
/// still hold one that is no time (`"1dd"`), and reading it fails the run in words,
/// never a quest that silently can't repeat.
#[test]
fn base_a_time_no_build_checked_that_is_no_time_fails_the_read() {
    let Some(backend) = backend() else { return };
    let linked = base_questbook(&backend);
    let quest = Bq {
        id: "daily",
        kills: vec![("kill", PREY, 1)],
        repeat: Some("1dd"),
        ..Bq::default()
    };
    let mut r = base_rig(
        &backend,
        &linked,
        base_chapter(0, &[quest]),
        vec![ANNE],
        &[],
    );
    let b = Bytes::default()
        .uint(ANNE.peer)
        .uint(ANNE.high)
        .uint(ANNE.low)
        .uint(ANNE.body)
        .uint(ANNE.body_id)
        .uint(1)
        .text(PREY)
        .done();
    const AT: u32 = 3 << 20;
    r.run.m.mem.ensure(AT + b.len() as u32 + 8);
    r.run.m.mem.write(AT, &b).unwrap();
    let failed = r.run.call(
        "patina.dispatch.Questbook.on.game:happenings.happened",
        &[
            Val::I32(1),
            Val::I64(CARRIER.0 as i64),
            Val::I64(CARRIER.1 as i64),
            Val::I64(i64::from(AT)),
            Val::I64(0),
        ],
    );
    assert!(failed.is_err(), "{failed:?}");
    let said = format!("{:?}", r.run.host().failing);
    assert!(said.contains("is no time"), "{said}");
}
