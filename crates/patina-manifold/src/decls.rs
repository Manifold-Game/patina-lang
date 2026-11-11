//! Components as parts, and the mod's declarations (host-api, "Compiling onto the
//! host"; script-host-access §1.6).
//!
//! A component's server-only vars are its base part `<mod>:<component>`, which always
//! exists; each synced audience in use is a part `<mod>:<component>--<audience>`.
//! Part keys and field names come from source names, so an edit to a body never
//! changes them and the engine reloads the code live.

use patina_host::{HostBundle, Value};
use patina_sema::{Audience, ComponentSig, Const, Ty};

/// `CoinPurse` → `coin_purse`.
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// The engine's stable type id of a key: FNV-1a over its bytes
/// (`manifold_mod_types::type_id_hash`).
pub fn type_id(key: &str) -> u64 {
    patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET)
}

/// One engine component a script component compiles into.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Part {
    /// `counter--public`.
    pub local_id: String,
    pub audience: Audience,
    /// The component's vars this part holds, by index.
    pub vars: Vec<usize>,
}

impl Part {
    pub fn key(&self, mod_id: &str) -> String {
        format!("{mod_id}:{}", self.local_id)
    }
}

/// A component's parts: the base part first, then each synced audience in use.
pub fn parts(c: &ComponentSig) -> Vec<Part> {
    let base = snake(&c.name);
    let mut out = vec![Part {
        local_id: base.clone(),
        audience: Audience::Server,
        vars: Vec::new(),
    }];
    for (i, v) in c.vars.iter().enumerate() {
        let local_id = match v.audience.part_suffix() {
            None => base.clone(),
            Some(s) => format!("{base}--{s}"),
        };
        match out.iter_mut().find(|p| p.local_id == local_id) {
            Some(p) => p.vars.push(i),
            None => out.push(Part {
                local_id,
                audience: v.audience,
                vars: vec![i],
            }),
        }
    }
    out
}

/// A var's field kind (`FieldKindWire`).
fn field_kind(ty: Ty) -> Value {
    Value::unit(match ty {
        Ty::Int => "I64",
        Ty::Bool => "Bool",
        _ => "String",
    })
}

/// The postcard bytes of a part's starting value.
pub fn default_bytes(c: &ComponentSig, part: &Part) -> Vec<u8> {
    let mut out = Vec::new();
    for &i in &part.vars {
        match &c.vars[i].init {
            Const::Int(n) => {
                patina_host::value::write_varint(patina_host::value::zigzag(*n), &mut out)
            }
            Const::Bool(b) => out.push(u8::from(*b)),
            Const::Str(s) => {
                patina_host::value::write_varint(s.len() as u64, &mut out);
                out.extend_from_slice(s.as_bytes());
            }
        }
    }
    out
}

/// What the declarations say about one system.
#[derive(Clone, Debug)]
pub struct SystemDecl {
    pub name: String,
    pub read_set: Vec<u64>,
    pub write_set: Vec<u64>,
    pub components: Vec<u64>,
}

/// A declared handler system (`ScriptDecls.handlers`): the engine fills its inbox
/// with the events of these kinds (script-host-access §1.1, as built).
#[derive(Clone, Debug)]
pub struct HandlerDecl {
    pub system: String,
    /// Entity-event kinds, as the entity interface's `event-kinds` bits.
    pub entity_kinds: u32,
}

/// Where entity-event kinds start in a `HandlerDecl.kinds` mask: host-event kinds
/// take the low half (the engine's `ENTITY_KINDS_SHIFT`).
pub const ENTITY_KINDS_SHIFT: u32 = 32;

pub struct DeclInput<'a> {
    pub mod_id: &'a str,
    pub components: &'a [ComponentSig],
    pub systems: &'a [SystemDecl],
    pub handlers: &'a [HandlerDecl],
    /// Each part's persist version, by part local id.
    pub persist: &'a dyn Fn(&str) -> u16,
}

/// The mod's `ModDeclarations`, encoded at the host's envelope version.
pub fn encode(bundle: &HostBundle, input: &DeclInput<'_>) -> Result<Vec<u8>, String> {
    let def = bundle
        .schemas
        .payloads
        .get("mod-declarations")
        .ok_or("the host contract has no mod-declarations payload")?;
    let version = def
        .envelope
        .ok_or("mod-declarations is not an envelope payload")?;
    let start_version = bundle
        .schemas
        .payloads
        .get("start-context")
        .and_then(|p| p.envelope)
        .unwrap_or(1);

    let mut components = Vec::new();
    let mut part_decls = Vec::new();
    for c in input.components {
        for p in parts(c) {
            let schema: Vec<Value> = p
                .vars
                .iter()
                .map(|&i| {
                    Value::record([
                        ("name", Value::str(c.vars[i].name.clone())),
                        ("kind", field_kind(c.vars[i].ty)),
                    ])
                })
                .collect();
            let replication = match p.audience {
                Audience::Server => Value::unit("ServerOnly"),
                _ => Value::variant(
                    "Replicated",
                    Value::record([("mode", Value::unit("OnChange"))]),
                ),
            };
            components.push(Value::record([
                ("local_id", Value::str(p.local_id.clone())),
                ("schema", Value::List(schema)),
                ("replication", replication),
                ("default", Value::some(Value::Bytes(default_bytes(c, &p)))),
                ("opaque", Value::Bool(false)),
                (
                    "persist",
                    Value::some(Value::record([
                        (
                            "version",
                            Value::Uint(u64::from((input.persist)(&p.local_id))),
                        ),
                        ("upgrade", Value::Bool(false)),
                    ])),
                ),
            ]));
            part_decls.push(Value::record([
                ("component", Value::str(p.local_id.clone())),
                ("logical", Value::str(snake(&c.name))),
                (
                    "vars",
                    Value::list(p.vars.iter().map(|&i| Value::str(c.vars[i].name.clone()))),
                ),
            ]));
        }
    }
    let systems: Vec<Value> = input
        .systems
        .iter()
        .map(|s| {
            let ids = |v: &[u64]| Value::list(v.iter().map(|x| Value::Uint(*x)));
            Value::record([
                ("name", Value::str(s.name.clone())),
                ("schedule", Value::unit("ServerTick")),
                ("read_set", ids(&s.read_set)),
                ("write_set", ids(&s.write_set)),
                ("read_components", ids(&s.components)),
                ("write_components", ids(&s.components)),
                (
                    "domains",
                    Value::list([Value::record([
                        ("domain", Value::unit("Entity")),
                        ("read", Value::Bool(true)),
                        ("write", Value::Bool(true)),
                    ])]),
                ),
            ])
        })
        .collect();
    let handlers: Vec<Value> = input
        .handlers
        .iter()
        .map(|h| {
            Value::record([
                ("system", Value::str(h.system.clone())),
                (
                    "kinds",
                    Value::Uint(u64::from(h.entity_kinds) << ENTITY_KINDS_SHIFT),
                ),
                ("spaces", Value::List(vec![])),
            ])
        })
        .collect();
    let manifest = |systems: Vec<Value>, resources: Vec<Value>| {
        Value::record([
            ("plugin_id", Value::str(input.mod_id)),
            ("systems", Value::List(systems)),
            ("components", Value::List(components.clone())),
            ("host_resources", Value::List(resources)),
        ])
    };
    let value = Value::record([
        ("format_version", Value::Uint(u64::from(version))),
        (
            "start_context_version",
            Value::Uint(u64::from(start_version)),
        ),
        ("shared", Value::list([manifest(vec![], vec![])])),
        ("server", Value::list([manifest(systems, vec![])])),
        ("client", Value::list([manifest(vec![], vec![])])),
        (
            "runtime",
            Value::some(Value::record([("memory", Value::unit("Scratch"))])),
        ),
        (
            "script",
            Value::some(Value::record([
                ("handlers", Value::List(handlers)),
                ("parts", Value::List(part_decls)),
            ])),
        ),
    ]);
    patina_host::value::encode(&bundle.schemas, &def.shape, &value)
}
