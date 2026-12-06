//! Which body of a holder a checked, lowered or linked function is.

/// Which body of a component (or any holder: a block, an item kind, a struct's
/// functions) a function is. The database keys its checked and lowered bodies by it,
/// a backend links them by it, and the language server finds what a body's code
/// says by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BodyRef {
    /// A handler, by its place in the holder's handlers.
    Handler(usize),
    /// A function, by its place in the holder's functions.
    Fn(usize),
    /// The component's `upgrade(old)` [O5].
    Upgrade,
    /// The function the compiler made for a setting or `var` a brain names as a
    /// target, by its place in `patina_sema::brains::target_getters` [H2].
    Getter(usize),
    /// The check a block timer's code opens with when it reads only the world, by
    /// its handler's index: the block system asks it once for the type's blocks
    /// due in one world in one tick (`patina_sema::blocks::world_check`, the engine
    /// note of B4).
    Check(usize),
    /// A copy of generic function `.0` for the struct types a call gives it, the
    /// mod's `.1`th copy [X3; generics per type].
    Instance(usize, usize),
}
