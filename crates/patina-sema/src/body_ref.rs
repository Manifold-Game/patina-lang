//! Which body of a holder a checked, lowered or linked function is.

/// Which body of a component (or any holder: a block, an item kind, a struct's
/// functions) a function is. The database keys its checked and lowered bodies by it,
/// a backend links them by it, a host's checker rules ([`crate::dialect`]) see the
/// mod's bodies by it, and the language server finds what a body's code says by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BodyRef {
    /// A handler, by its place in the holder's handlers.
    Handler(usize),
    /// A function, by its place in the holder's functions.
    Fn(usize),
    /// The component's `upgrade(old)` [O5].
    Upgrade,
    /// A function a host's rules made for the holder, by the host's own count
    /// ([`crate::dialect::Dialect::made_bodies`]): Manifold's for a setting or `var`
    /// a brain names as a target [H2].
    Getter(usize),
    /// A check a host's rules made of a handler's code, by the handler's index
    /// ([`crate::dialect::Dialect::made_bodies`]): Manifold's for a block timer whose
    /// code opens with a check that reads only the world, which the block system asks
    /// once for the type's blocks due in one world in one tick (the engine note of
    /// B4).
    Check(usize),
    /// A copy of generic function `.0` for the struct types a call gives it, the
    /// mod's `.1`th copy [X3; generics per type].
    Instance(usize, usize),
}
