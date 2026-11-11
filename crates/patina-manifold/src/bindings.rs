//! The Patina surface of Manifold's host, and how each binding lowers onto it
//! (docs/compiler-architecture.md, "Bindings: Patina names to host functions").
//!
//! The first slice has one event and one function. Each row names its host target
//! by the host description's own names (`Entity.interacted`, `Player.tell`), and
//! [`resolve`] reads every number the backend needs (event bits, variant indices,
//! interfaces) from the host bundle, never from constants here. When the language has
//! its foreign-function form, these rows move into a host prelude written in Patina.

use patina_host::{
    BindingId, EventParam, EventSig, HostBundle, MethodSig, ParamSig, Prelude, SurfaceTy,
};

/// `on use(by)`: an entity was used [C1]: a press of its use volume, or a completed
/// hold.
pub const USE: BindingId = BindingId(1);
/// `player.tell(message)`: a chat line for one player [M7].
pub const PLAYER_TELL: BindingId = BindingId(2);

/// What the checker sees.
pub fn prelude() -> Prelude {
    Prelude {
        events: vec![EventSig {
            name: "use".into(),
            params: vec![EventParam {
                name: "user".into(),
                ty: SurfaceTy::Entity,
                filters: vec![SurfaceTy::Player],
            }],
            id: USE,
            doc: "Something used this entity: a player's press on one of its use volumes, or a hold that completed.".into(),
        }],
        methods: vec![MethodSig {
            receiver: SurfaceTy::Player,
            name: "tell".into(),
            params: vec![ParamSig {
                name: "message".into(),
                ty: SurfaceTy::Text,
            }],
            result: SurfaceTy::Unit,
            id: PLAYER_TELL,
            server_only: true,
            computes_only: false,
            doc: "Show the player a chat line. Sent when the run succeeds; a failed run sends nothing.".into(),
        }],
    }
}

/// The host facts the backend lowers onto, read from the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The contract version imports name (`0.2.0`).
    pub version: String,
    /// `interacted`'s bit in the entity channel's subscription mask.
    pub interacted_bit: u32,
    /// `EntityEvent::Interacted`'s variant index in the `entity-events` payload.
    pub interacted_variant: u32,
    /// `HostEvent::Entity`'s variant index in the `host-events` payload: how a
    /// declared handler receives an entity event.
    pub entity_record_variant: u32,
    /// The `InteractKind`s that are a use: a press, and a hold that completed.
    pub use_kinds: Vec<u32>,
    /// `tell`'s interface (`manifold:entity/messages@0.2.0`) and function.
    pub tell: (String, String),
    /// The text payload's type (`LocalizedText`), and the key whose single `text`
    /// argument is shown as written in every language.
    pub text_type: String,
    pub plain_key: String,
}

fn split_function(function: &str, version: &str) -> Result<(String, String), String> {
    let (iface, func) = function
        .split_once('#')
        .ok_or_else(|| format!("`{function}` names no function"))?;
    Ok((format!("{iface}@{version}"), func.to_string()))
}

pub fn resolve(bundle: &HostBundle) -> Result<Resolved, String> {
    let d = &bundle.description;
    let version = d.contract_version.clone();
    let interacted = d.event("Entity", "interacted")?;
    if interacted.channel != "entity" {
        return Err(format!(
            "`interacted` arrives on the {} channel; this backend expects entity",
            interacted.channel
        ));
    }
    let variant_name = interacted
        .payload
        .rsplit("::")
        .next()
        .unwrap_or(&interacted.payload)
        .to_string();
    let variant = bundle.schemas.variant("EntityEvent", &variant_name)?;
    // A declared handler takes entity events as `HostEvent::Entity` records
    // (script-host-access §1.1, as built); an engine without it has no declared
    // entity-event handlers.
    let entity_record_variant = bundle
        .schemas
        .variant("HostEvent", "Entity")
        .map_err(|e| format!("this engine takes no declared entity-event handlers: {e}"))?
        .index;
    let mut use_kinds = Vec::new();
    for kind in ["Used", "HoldCompleted"] {
        use_kinds.push(bundle.schemas.variant("InteractKind", kind)?.index);
    }
    let tell = d.member("Player", "tell")?;
    if tell.sides != "server" {
        return Err(format!(
            "`Player.tell` runs on {}; this backend expects the server",
            tell.sides
        ));
    }
    let tell = split_function(&tell.function, &version)?;
    // The text payload: a key and named arguments (`LocalizedText`), whose first
    // argument kind is plain text.
    bundle.schemas.fields("LocalizedText")?;
    bundle.schemas.variant("LocArg", "Str")?;
    Ok(Resolved {
        version,
        interacted_bit: interacted.bit,
        interacted_variant: variant.index,
        entity_record_variant,
        use_kinds,
        tell,
        text_type: "LocalizedText".into(),
        // The engine's verbatim-text key (`manifold-l10n-types::PLAIN_KEY`). Literals
        // become catalog keys of the mod once text is collected for translation [C11].
        plain_key: "engine.plain".into(),
    })
}
