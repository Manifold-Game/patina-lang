//! The surface the checker sees: Patina names for host events and functions, with
//! Patina types. A host backend provides these and says how each lowers onto the host
//! (docs/compiler-architecture.md, "Bindings"). The checker never reads `host.json`
//! names directly, so it stays the same whatever the host calls things.

/// A type as a binding states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceTy {
    Int,
    Bool,
    /// Internal text, never translated [C11].
    Str,
    /// Player-facing text [C11]; a string literal is text where text is expected.
    Text,
    Entity,
    Player,
    Unit,
}

/// A binding's stable number within its host backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BindingId(pub u32);

/// An event a component can handle: `on use(by: Player)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventSig {
    pub name: String,
    /// Parameters by position [D21]: each with the type it has, and the narrower types
    /// a handler may name to filter which events it runs for.
    pub params: Vec<EventParam>,
    pub id: BindingId,
    pub doc: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventParam {
    /// What the host calls it (for messages).
    pub name: String,
    pub ty: SurfaceTy,
    pub filters: Vec<SurfaceTy>,
}

/// A function on a built-in type: `player.tell(message)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MethodSig {
    pub receiver: SurfaceTy,
    pub name: String,
    pub params: Vec<ParamSig>,
    pub result: SurfaceTy,
    pub id: BindingId,
    /// Whether it may run only on the server.
    pub authority_only: bool,
    /// Whether code that computes only (H3) may call it.
    pub computes_only: bool,
    pub doc: String,
}

/// A parameter: the first is bare, the rest labelled [C12].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSig {
    pub name: String,
    pub ty: SurfaceTy,
}

/// Everything a host offers at the surface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prelude {
    pub events: Vec<EventSig>,
    pub methods: Vec<MethodSig>,
}

impl Prelude {
    pub fn event(&self, name: &str) -> Option<&EventSig> {
        self.events.iter().find(|e| e.name == name)
    }
    pub fn method(&self, receiver: SurfaceTy, name: &str) -> Option<&MethodSig> {
        self.methods
            .iter()
            .find(|m| m.receiver == receiver && m.name == name)
    }
    pub fn methods_of(&self, receiver: SurfaceTy) -> impl Iterator<Item = &MethodSig> {
        self.methods.iter().filter(move |m| m.receiver == receiver)
    }
}
