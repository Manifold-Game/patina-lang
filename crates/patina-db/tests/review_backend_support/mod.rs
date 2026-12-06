//! Shared by the `review_backend_*` tests: a mod built from strings through every
//! stage against Manifold's real host bundle, and its linked PIR run in the
//! interpreter against a scripted host (`patina_interp::scripted`), so a test sees
//! what the generated glue asks of the engine. Without an engine
//! they fail (`review_driver_support/engine.rs`).
#![allow(dead_code)]

use patina_manifold::ManifoldLinked;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_host::HostBundle;
use patina_interp::scripted::Scripted;
use patina_interp::{Machine, Trap, Val};
use patina_manifold::{Backend, Linked};
use patina_sema::Assets;

#[path = "../review_driver_support/engine.rs"]
mod engine;
#[allow(unused_imports)]
pub use engine::{add_base_sockets, backend, engine, root, without};

/// The interpreter's front end over `backend`'s prelude, with its host's fail codes
/// in place, as the backend reads the prelude.
pub fn front(backend: &patina_manifold::Backend) -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&backend.hooks.fail_codes),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}

pub fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

/// A file of the base library checkout (`PATINA_MANIFOLD_BASE`, else the `base/` link
/// at the top of this repository), by its path there (`base-quests/scripts/x.pta`).
pub fn read_base(rel: &str) -> String {
    let base = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root().join("base"));
    std::fs::read_to_string(base.join(rel)).unwrap_or_else(|e| {
        panic!(
            "{rel} in the base library at {}: {e} (link a manifold-base checkout at base/ or \
             set PATINA_MANIFOLD_BASE)",
            base.display()
        )
    })
}

/// The corpus's catalog: the examples' assets, actions and player components.
pub fn assets() -> Assets {
    let mut a = Assets::parse(&read("examples/assets.txt"));
    engine::add_base_sockets(&mut a);
    // And the engine's blocks, as the driver adds them [rung 16].
    patina_manifold::assets::add_engine(&mut a, &engine::engine_content());
    patina_manifold::assets::finish(&mut a);
    a
}

/// The mod id every test mod here has.
pub const MOD: &str = "game";

/// A mod of `files` (path under `scripts/`, text), built.
pub fn build(backend: &Arc<Backend>, files: &[(&str, &str)]) -> Build {
    build_with(backend, files, assets())
}

pub fn build_with(backend: &Arc<Backend>, files: &[(&str, &str)], assets: Assets) -> Build {
    let mut db = Db::new(backend.clone());
    db.set_assets(assets);
    for (path, text) in files {
        db.set_file(&format!("scripts/{path}"), text.to_string());
    }
    db.build(MOD, &Default::default())
}

/// The linked module of a build that must have no error.
pub fn linked(b: Build) -> Linked {
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "no error wanted: {errors:#?}");
    b.linked.expect("it links")
}

/// The first error's code and message.
pub fn first_error(b: &Build) -> (&'static str, String) {
    let d = b
        .diagnostics
        .iter()
        .find(|d| d.is_error())
        .unwrap_or_else(|| panic!("an error wanted: {:?}", b.diagnostics));
    (d.code, d.message.clone())
}

/// The engine's id of part `local` of the test mod (`counter--public`).
pub fn part(local: &str) -> u64 {
    patina_manifold::decls::type_id(&format!("{MOD}:{local}"))
}

// ---- postcard, as the engine writes it -------------------------------------------

pub fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

pub fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

/// A part's bytes from its fields.
#[derive(Default)]
pub struct Bytes(pub Vec<u8>);

impl Bytes {
    pub fn int(mut self, n: i64) -> Self {
        varint(zigzag(n), &mut self.0);
        self
    }
    pub fn uint(mut self, n: u64) -> Self {
        varint(n, &mut self.0);
        self
    }
    pub fn float(mut self, x: f64) -> Self {
        self.0.extend_from_slice(&x.to_le_bytes());
        self
    }
    pub fn byte(mut self, b: u8) -> Self {
        self.0.push(b);
        self
    }
    pub fn text(mut self, s: &str) -> Self {
        varint(s.len() as u64, &mut self.0);
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    pub fn done(self) -> Vec<u8> {
        self.0
    }
}

/// What triggers a predicted run.
#[derive(Clone, Copy)]
pub enum Trigger {
    Press,
    Release { held: u32 },
    MotionEnded { reason: u16 },
}

/// A postcard `ReactionCallWire` for body `entity`.
pub fn reaction(server: bool, entity: u64, trigger: Trigger) -> Vec<u8> {
    reaction_seeded(server, entity, trigger, 9)
}

/// [`reaction`] with the call's `seed`, which `random` in the run draws from (P7).
pub fn reaction_seeded(server: bool, entity: u64, trigger: Trigger, seed: u64) -> Vec<u8> {
    let mut out = Vec::new();
    varint(100, &mut out); // input_tick
    varint(0, &mut out); // seq
    out.push(u8::from(server));
    varint(1, &mut out); // player
    varint(entity, &mut out);
    out.push(0); // item: none
    match trigger {
        Trigger::Press => varint(0, &mut out),
        Trigger::Release { held } => {
            varint(1, &mut out);
            varint(u64::from(held), &mut out);
        }
        Trigger::MotionEnded { reason } => {
            varint(2, &mut out);
            varint(u64::from(reason), &mut out);
        }
    }
    varint(seed, &mut out);
    for x in [0.0f64, 64.0, 0.0] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    for x in [0.0f32; 3] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out.push(1); // on_ground
    out.extend_from_slice(&0f32.to_le_bytes());
    out.extend_from_slice(&0f32.to_le_bytes());
    for x in [0.0f64, 65.6, 0.0] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    for x in [0.0f32, 0.0, 1.0] {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}

/// Where a test puts bytes it hands the guest: above the guest's heap, below the
/// host's own memory.
const INPUT: u32 = 3 << 20;

/// A linked module on a scripted host.
pub struct Run<'m> {
    pub m: Machine<'m, Scripted>,
}

impl<'m> Run<'m> {
    pub fn new(linked: &'m Linked, host: Scripted) -> Self {
        Run {
            m: Machine::new(&linked.pir, host),
        }
    }

    pub fn host(&mut self) -> &mut Scripted {
        &mut self.m.host
    }

    /// Call a function of the module.
    pub fn call(&mut self, name: &str, args: &[Val]) -> Result<Vec<Val>, Trap> {
        self.m.call(name, args)
    }

    /// The engine's call of predicted entry `qualified`
    /// (`FrostStaff.press@game:cast`), on the machine the host plays.
    pub fn predicted(
        &mut self,
        qualified: &str,
        entity: u64,
        trigger: Trigger,
    ) -> Result<(), Trap> {
        self.predicted_seeded(qualified, entity, trigger, 9)
    }

    /// [`Self::predicted`], the call carrying `seed`.
    pub fn predicted_seeded(
        &mut self,
        qualified: &str,
        entity: u64,
        trigger: Trigger,
        seed: u64,
    ) -> Result<(), Trap> {
        let server = self.m.host.server;
        let bytes = reaction_seeded(server, entity, trigger, seed);
        self.m.mem.ensure(INPUT + bytes.len() as u32 + 8);
        self.m.mem.write(INPUT, &bytes).unwrap();
        self.m.host.predicted = true;
        let out = self.m.call(
            &format!("patina.predicted.{qualified}"),
            &[
                Val::I32(1),
                Val::I32(INPUT as i32),
                Val::I32(bytes.len() as i32),
            ],
        );
        self.m.host.predicted = false;
        // What the engine's post-return does: the call's heap is dropped.
        if out.is_ok() {
            self.m.call("patina.rt.post", &[Val::I32(0)])?;
        }
        out.map(|_| ())
    }

    /// The handler system's dispatch of one event of `component` (`use`, `touch`)
    /// on `target`, from `other`.
    pub fn dispatch(
        &mut self,
        component: &str,
        event: &str,
        target: (u64, u64),
        other: (u64, u64),
    ) -> Result<(), Trap> {
        let out = self.m.call(
            &format!("patina.dispatch.{component}.{event}"),
            &[
                Val::I32(1),
                Val::I64(target.0 as i64),
                Val::I64(target.1 as i64),
                Val::I64(other.0 as i64),
                Val::I64(other.1 as i64),
            ],
        );
        if out.is_ok() {
            self.m.call("patina.rt.post", &[Val::I32(0)])?;
        }
        out.map(|_| ())
    }
}

/// An answer that writes an `ok` with nothing in it at the return area, which is
/// the import's last argument.
pub fn ok(cx: &mut patina_interp::scripted::Cx<'_>, args: &[Val]) -> Result<Vec<Val>, Trap> {
    let rp = args[args.len() - 1].i32() as u32;
    for k in 0..4 {
        cx.u64(rp + 8 * k, 0);
    }
    Ok(vec![])
}

// ---- the declarations, read back ---------------------------------------------------

use patina_host::Value;

/// The mod's declarations, decoded against the engine's own schema.
pub fn declared(backend: &Backend, linked: &Linked) -> Value {
    let def = backend
        .bundle
        .schemas
        .payloads
        .get("mod-declarations")
        .expect("the payload");
    patina_host::value::decode(
        &backend.bundle.schemas,
        &def.shape,
        &linked.manifold().declarations,
    )
    .expect("the declarations decode")
}

/// `value.a.b.c`.
pub fn at<'v>(value: &'v Value, path: &str) -> &'v Value {
    let mut v = value;
    for name in path.split('.') {
        // An `Option` is looked through.
        if let Value::Option(Some(inner)) = v {
            v = inner;
        }
        v = v
            .field(name)
            .unwrap_or_else(|| panic!("no `{name}` of `{path}` in {v:?}"));
    }
    if let Value::Option(Some(inner)) = v {
        v = inner;
    }
    v
}

pub fn items(value: &Value) -> &[Value] {
    match value {
        Value::List(items) => items,
        other => panic!("a list wanted: {other:?}"),
    }
}

pub fn text(value: &Value) -> &str {
    match value {
        Value::Str(s) => s,
        other => panic!("text wanted: {other:?}"),
    }
}

pub fn uint(value: &Value) -> u64 {
    match value {
        Value::Uint(n) => *n,
        other => panic!("a number wanted: {other:?}"),
    }
}

/// A handler's `kinds` mask, however wide the engine wrote it (a `u128`: host kinds
/// below [`entity_shift`], entity kinds from it).
pub fn mask(value: &Value) -> u128 {
    match value {
        Value::Uint(n) => u128::from(*n),
        Value::Uint128(n) => *n,
        other => panic!("a mask wanted: {other:?}"),
    }
}

/// Where `backend`'s engine starts entity-event kinds in a handler's mask: 64 with
/// `host_kinds_wide`, 32 before it.
pub fn entity_shift(backend: &Backend) -> u32 {
    patina_manifold::decls::entity_kinds_shift(&backend.bundle)
}

/// The schema of part `local` (`counter--public`): each field's name and kind.
pub fn schema_of(decls: &Value, local: &str) -> Vec<(String, Value)> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return items(at(c, "schema"))
                    .iter()
                    .map(|f| (text(at(f, "name")).to_string(), at(f, "kind").clone()))
                    .collect();
            }
        }
    }
    panic!("no part `{local}` declared");
}

/// The declared default bytes of part `local`.
pub fn default_of(decls: &Value, local: &str) -> Vec<u8> {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            if text(at(c, "local_id")) == local {
                return match at(c, "default") {
                    Value::Bytes(b) => b.clone(),
                    Value::List(l) => l.iter().map(|x| uint(x) as u8).collect(),
                    other => panic!("bytes wanted: {other:?}"),
                };
            }
        }
    }
    panic!("no part `{local}` declared");
}

// ---- a fresh entity, and the engine's word on each host function ---------------

/// Give `entity` every part the mod declares, at its declared default: a fresh
/// entity of an archetype that lists them all. On the player's machine
/// (`replicated_only`) only the parts that reach it.
pub fn fresh(host: &mut Scripted, decls: &Value, entity: u64, replicated_only: bool) {
    for manifest in items(at(decls, "server")) {
        for c in items(at(manifest, "components")) {
            let server_only =
                matches!(at(c, "replication"), Value::Variant(n, _) if n == "ServerOnly");
            if replicated_only && server_only {
                continue;
            }
            let local = text(at(c, "local_id"));
            host.parts
                .insert((entity, part(local)), default_of(decls, local));
        }
    }
}

/// What a predicted handler may do with each host function outside `server { }`,
/// as the engine says: `host.json` where it describes the function, else the
/// function's interface in `ATTRIBUTES.toml` (which `host.json` is generated
/// from). Read from the engine checkout, never from a list here.
pub struct Classes {
    host: HostBundle,
    /// Interface to (its class, its per-function classes).
    attributes: std::collections::BTreeMap<String, (String, Vec<(String, String)>)>,
}

fn unquote(s: &str) -> String {
    s.trim().trim_matches('"').to_string()
}

impl Classes {
    pub fn read(engine: &std::path::Path) -> Classes {
        let wit = engine.join("crates/manifold-wit/wit");
        let text = std::fs::read_to_string(wit.join("ATTRIBUTES.toml")).expect("ATTRIBUTES.toml");
        let mut attributes = std::collections::BTreeMap::new();
        let mut iface = String::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix("[\"").and_then(|r| r.strip_suffix("\"]")) {
                iface = name.to_string();
                attributes.insert(iface.clone(), (String::new(), Vec::new()));
            } else if let Some(v) = line.strip_prefix("predicted = ") {
                if let Some(e) = attributes.get_mut(&iface) {
                    e.0 = unquote(v);
                }
            } else if let Some(v) = line.strip_prefix("predicteds = ") {
                let inner = v.trim().trim_start_matches('{').trim_end_matches('}');
                for pair in inner.split(',') {
                    if let (Some((k, c)), Some(e)) =
                        (pair.split_once('='), attributes.get_mut(&iface))
                    {
                        e.1.push((unquote(k), unquote(c)));
                    }
                }
            }
        }
        Classes {
            host: HostBundle::read_manifold_checkout(engine).expect("the host bundle"),
            attributes,
        }
    }

    /// The class of import `name` (`manifold:entity/entity#ref-of`): `route`,
    /// `read`, `server`, or `absent` when the engine says nothing of it.
    pub fn of(&self, name: &str) -> String {
        if let Some(c) = self.host.description.predicted_of(name) {
            return c.to_string();
        }
        let (iface, func) = name.split_once('#').unwrap_or((name, ""));
        match self.attributes.get(iface) {
            Some((class, each)) => each
                .iter()
                .find(|(f, _)| f == func)
                .map(|(_, c)| c.clone())
                .unwrap_or_else(|| {
                    if class.is_empty() {
                        "absent".into()
                    } else {
                        class.clone()
                    }
                }),
            None => "absent".into(),
        }
    }
}

/// A connected player as the engine lists them: their connection, their lasting
/// id's halves, and their body (handle, lasting id) when they have one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Connected {
    pub peer: u64,
    pub high: u64,
    pub low: u64,
    pub body: Option<(u64, u64)>,
}

/// `entity.players` over what `players` gives each time, and the engine's
/// direct lookups of one player (E13: `player-of` a body, `player-by-id`,
/// `player-by-peer`) over the same, each laid out by the engine's WIT.
pub fn players_mocks(
    h: &mut Scripted,
    backend: &Backend,
    players: impl Fn() -> Vec<Connected> + Clone + 'static,
) {
    use patina_wasm::abi::Types;
    let t = Types::new(&backend.resolve);
    let iface = format!("manifold:entity/entity@{}", backend.resolved.version);
    let ret = t.result_of(&iface, "players").unwrap();
    let (ppo, ok, _) = t.result_payload(&ret).unwrap();
    let entry = t.list_element(&ok.unwrap()).unwrap();
    let size = t.size(&entry) as usize;
    let (player_off, player_ref) = t.field(&entry, "player").unwrap();
    let (peer_off, _) = t.field(&player_ref, "peer").unwrap();
    let (id_off, pid) = t.field(&player_ref, "id").unwrap();
    let (hi_off, _) = t.field(&pid, "high").unwrap();
    let (lo_off, _) = t.field(&pid, "low").unwrap();
    let (body_off, body) = t.field(&entry, "body").unwrap();
    let (bpo, eref) = t.option_payload(&body).unwrap();
    let (ent_off, _) = t.field(&eref, "entity").unwrap();
    let (eid_off, _) = t.field(&eref, "id").unwrap();
    // One entry's bytes.
    let bytes = move |p: &Connected| {
        let mut e = vec![0u8; size];
        let mut put = |off: u32, v: u64| {
            e[off as usize..off as usize + 8].copy_from_slice(&v.to_le_bytes());
        };
        put(player_off + peer_off, p.peer);
        put(player_off + id_off + hi_off, p.high);
        put(player_off + id_off + lo_off, p.low);
        if let Some((ent, eid)) = p.body {
            put(body_off + bpo + ent_off, ent);
            put(body_off + bpo + eid_off, eid);
        }
        e[body_off as usize] = u8::from(p.body.is_some());
        e
    };
    let all = players.clone();
    h.on("manifold:entity/entity#players", move |cx, args| {
        let rp = args[0].i32() as u32;
        let list = all();
        let table: Vec<u8> = list.iter().flat_map(&bytes).collect();
        let at = cx.alloc(&table);
        cx.u8(rp, 0);
        cx.u32(rp + ppo, at);
        cx.u32(rp + ppo + 4, list.len() as u32);
        Ok(vec![])
    });
    // `result<option<player-entry>, query-error>`: the entry where the option's
    // payload is.
    let one = t.result_of(&iface, "player-of").unwrap();
    let (opo, ook, _) = t.result_payload(&one).unwrap();
    let (epo, _) = t.option_payload(&ook.unwrap()).unwrap();
    type Pick = fn(&Connected, &[Val]) -> bool;
    let lookups: [(&str, Pick); 3] = [
        ("player-of", |p, a| {
            p.body.is_some_and(|(e, _)| e == a[0].i64() as u64)
        }),
        ("player-by-id", |p, a| {
            p.high == a[0].i64() as u64 && p.low == a[1].i64() as u64
        }),
        ("player-by-peer", |p, a| p.peer == a[0].i64() as u64),
    ];
    for (func, pick) in lookups {
        let all = players.clone();
        h.on(
            &format!("manifold:entity/entity#{func}"),
            move |cx, args| {
                let rp = args[args.len() - 1].i32() as u32;
                cx.u8(rp, 0);
                match all().iter().find(|p| pick(p, args)) {
                    Some(p) => {
                        let e = bytes(p);
                        cx.u8(rp + opo, 1);
                        let at = rp + opo + epo;
                        cx.mem.ensure(at + e.len() as u32 + 8);
                        cx.mem.write(at, &e).expect("mapped");
                    }
                    None => cx.u8(rp + opo, 0),
                }
                Ok(vec![])
            },
        );
    }
}
