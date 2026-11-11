//! Components as parts, and the mod's declarations (host-api, "Compiling onto the
//! host"; script-host-access §1.6; settings-declarations §1).
//!
//! A component's server-only vars are its base part `<mod>:<component>`, which always
//! exists; each synced audience in use is a part `<mod>:<component>--<audience>`; its
//! settings are a settings-only part `<mod>:<component>--settings`, which the inspector
//! and `/entity set` edit and code only reads. Part keys and field names come from
//! source names, so an edit to a body never changes them and the engine reloads the
//! code live.

use patina_host::{HostBundle, Value};
use patina_sema::{Audience, ComponentSig, Const, HostPrelude, Repr, Ty};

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
    /// The component's vars this part holds, by index; or its settings, for the
    /// settings part.
    pub vars: Vec<usize>,
    /// The settings part.
    pub settings: bool,
}

impl Part {
    pub fn key(&self, mod_id: &str) -> String {
        format!("{mod_id}:{}", self.local_id)
    }

    /// The type and starting value of member `i` of the part.
    pub fn member<'c>(&self, c: &'c ComponentSig, i: usize) -> (&'c str, Ty, &'c Const) {
        if self.settings {
            let s = &c.settings[i];
            (&s.name, s.ty, &s.init)
        } else {
            let v = &c.vars[i];
            (&v.name, v.ty, &v.init)
        }
    }

    /// Its frame slot index (settings follow the vars).
    pub fn slot(&self, c: &ComponentSig, i: usize) -> usize {
        if self.settings { c.vars.len() + i } else { i }
    }
}

/// A component's parts: the base part first, then each synced audience in use, then
/// the settings.
pub fn parts(c: &ComponentSig) -> Vec<Part> {
    let base = snake(&c.name);
    let mut out = vec![Part {
        local_id: base.clone(),
        audience: Audience::Server,
        vars: Vec::new(),
        settings: false,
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
                settings: false,
            }),
        }
    }
    if !c.settings.is_empty() {
        out.push(Part {
            local_id: format!("{base}--settings"),
            audience: Audience::Server,
            vars: (0..c.settings.len()).collect(),
            settings: true,
        });
    }
    out
}

/// A member's field kind (`FieldKindWire`).
fn field_kind(ty: Ty, prelude: &HostPrelude) -> Value {
    match ty {
        Ty::Int => Value::unit("I64"),
        Ty::Bool => Value::unit("Bool"),
        Ty::Float | Ty::Angle | Ty::Time => Value::unit("F64"),
        Ty::Enum(e) => Value::variant(
            "Enum",
            Value::list(prelude.enums[e as usize].cases.iter().map(|c| {
                Value::record([
                    ("name", Value::str(c.clone())),
                    ("fields", Value::List(vec![])),
                ])
            })),
        ),
        _ => Value::unit("String"),
    }
}

/// Postcard bytes of one member's value.
pub fn write_const(ty: Ty, value: &Const, out: &mut Vec<u8>) {
    use patina_host::value::{write_varint, zigzag};
    match value {
        Const::Int(n) if ty.is_floating() => out.extend_from_slice(&(*n as f64).to_le_bytes()),
        Const::Int(n) => write_varint(zigzag(*n), out),
        Const::Bool(b) => out.push(u8::from(*b)),
        Const::Float(b) => out.extend_from_slice(&f64::from_bits(*b).to_le_bytes()),
        Const::Enum(_, case) => write_varint(u64::from(*case), out),
        Const::Str(s) | Const::Asset(s) | Const::Part(s) => {
            write_varint(s.len() as u64, out);
            out.extend_from_slice(s.as_bytes());
        }
    }
}

/// The postcard bytes of a part's starting value.
pub fn default_bytes(c: &ComponentSig, part: &Part) -> Vec<u8> {
    let mut out = Vec::new();
    for &i in &part.vars {
        let (_, ty, init) = part.member(c, i);
        write_const(ty, init, &mut out);
    }
    out
}

/// A setting's metadata (`SettingMetaWire`): its tooltip and the control its type
/// picks.
fn setting_meta(c: &ComponentSig, i: usize) -> Value {
    let s = &c.settings[i];
    let control = match s.ty {
        Ty::Int | Ty::Float | Ty::Angle | Ty::Time => {
            let (quantity, display) = match s.ty {
                Ty::Angle => ("Angle", Some("deg")),
                Ty::Time => ("Time", Some("s")),
                _ => ("Plain", None),
            };
            Value::variant(
                "Number",
                Value::record([
                    ("range", Value::Option(None)),
                    ("step", Value::Option(None)),
                    ("quantity", Value::unit(quantity)),
                    (
                        "display",
                        Value::Option(display.map(|d| Box::new(Value::str(d)))),
                    ),
                ]),
            )
        }
        Ty::Host(h) if h.repr == Repr::EntityName => Value::unit("ModelPart"),
        _ => Value::unit("FromKind"),
    };
    Value::record([
        (
            "tooltip",
            Value::Option(s.tooltip.clone().map(|t| Box::new(Value::str(t)))),
        ),
        ("required", Value::Bool(false)),
        ("control", control),
    ])
}

/// What the declarations say about one system.
#[derive(Clone, Debug)]
pub struct SystemDecl {
    pub name: String,
    pub read_set: Vec<u64>,
    pub write_set: Vec<u64>,
    /// Components it reads.
    pub components: Vec<u64>,
    /// Components it writes (of those it reads).
    pub writes: Vec<u64>,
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
    pub prelude: &'a HostPrelude,
    pub systems: &'a [SystemDecl],
    pub handlers: &'a [HandlerDecl],
    /// Each part's persist version, by part local id.
    pub persist: &'a dyn Fn(&str) -> u16,
    /// `[permissions] uses`.
    pub uses: &'a [String],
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
                    let (name, ty, _) = p.member(c, i);
                    Value::record([
                        ("name", Value::str(name)),
                        ("kind", field_kind(ty, input.prelude)),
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
            let settings = if p.settings {
                Value::some(Value::record([
                    ("settings_only", Value::Bool(true)),
                    ("settings_of", Value::some(Value::str(snake(&c.name)))),
                    (
                        "entries",
                        Value::list(p.vars.iter().map(|&i| {
                            Value::record([
                                (
                                    "path",
                                    Value::list([Value::variant("Field", Value::Uint(i as u64))]),
                                ),
                                ("meta", setting_meta(c, i)),
                            ])
                        })),
                    ),
                ]))
            } else {
                Value::Option(None)
            };
            components.push(Value::record([
                ("local_id", Value::str(p.local_id.clone())),
                ("schema", Value::List(schema)),
                ("replication", replication),
                ("default", Value::some(Value::Bytes(default_bytes(c, &p)))),
                ("opaque", Value::Bool(false)),
                ("settings", settings),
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
            // Every part is declared, the settings part with its settings' names:
            // `--` in a key is kept for the parts a script component declares.
            part_decls.push(Value::record([
                ("component", Value::str(p.local_id.clone())),
                ("logical", Value::str(snake(&c.name))),
                (
                    "vars",
                    Value::list(p.vars.iter().map(|&i| Value::str(p.member(c, i).0))),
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
                ("write_components", ids(&s.writes)),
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
    let manifest = |systems: Vec<Value>| {
        Value::record([
            ("plugin_id", Value::str(input.mod_id)),
            ("systems", Value::List(systems)),
            ("components", Value::List(components.clone())),
            ("host_resources", Value::List(vec![])),
        ])
    };
    let value = Value::record([
        ("format_version", Value::Uint(u64::from(version))),
        (
            "start_context_version",
            Value::Uint(u64::from(start_version)),
        ),
        ("shared", Value::list([manifest(vec![])])),
        ("server", Value::list([manifest(systems)])),
        ("client", Value::list([manifest(vec![])])),
        (
            "permissions",
            Value::record([(
                "uses",
                Value::list(input.uses.iter().map(|u| Value::str(u.clone()))),
            )]),
        ),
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
