//! A host's declaration kinds as the checker holds them: which kind a unit is
//! ([`KindId`]), and the data a host keeps on a unit of its kinds ([`UnitExt`]).
//!
//! A host declares its kinds in its surface profile (`"kinds": { "actor": { "class":
//! "attached", … } }`). The checker gives every unit of a kind the core semantics of
//! the kind's class ([`KindClass`]): an attached unit has one copy per entity, a
//! per-handle one runs for one handle at a time, a tool's runs on no entity. What a
//! host knows of a kind beyond its class (a definition file a declaration joins, a
//! rule each stack's var keeps) it keeps on the unit itself, in [`UnitExt`], filled by
//! its dialect's [`crate::dialect::Dialect::item`] hook as the declaration is read; and
//! what it knows of one of the unit's handlers (how it runs a timer), on the handler
//! ([`crate::items::HandlerSig::ext`]).
//!
//! A Bevy host keeping, say, the schedule a `system` declaration names writes:
//!
//! ```
//! use std::hash::Hasher;
//! use patina_sema::kinds::{KindData, UnitExt};
//!
//! #[derive(Clone, Debug, PartialEq)]
//! struct Schedule(String);
//!
//! impl KindData for Schedule {
//!     fn shape(&self, what: &mut dyn Hasher, _places: &mut dyn Hasher) {
//!         what.write(self.0.as_bytes());
//!     }
//! }
//!
//! let mut ext = UnitExt::default();
//! ext.insert(Schedule("update".into()));
//! assert_eq!(ext.get::<Schedule>(), Some(&Schedule("update".into())));
//! ```

use std::any::Any;
use std::fmt;
use std::hash::Hasher;

pub use patina_host::surface::KindClass;
use patina_host::surface::SurfaceProfile;

/// One of a host's declaration kinds: its word's place in the surface profile, and
/// the class the profile gives it. Two kinds of one class (a Bevy host's `component`
/// and `resource`, both attached) are two ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KindId {
    class: KindClass,
    index: u16,
}

impl KindId {
    /// The kind the profile declares with `word`, if it declares one.
    pub fn of(profile: &SurfaceProfile, word: &str) -> Option<KindId> {
        let index = profile.kinds.keys().position(|w| w == word)?;
        Some(KindId {
            class: profile.kinds[word].class,
            index: index as u16,
        })
    }

    /// The core semantics of the kind.
    pub fn class(self) -> KindClass {
        self.class
    }

    /// The word that declares the kind, in `profile`.
    pub fn word(self, profile: &SurfaceProfile) -> Option<&str> {
        profile
            .kinds
            .keys()
            .nth(usize::from(self.index))
            .map(String::as_str)
    }
}

/// Data a host keeps on a unit of one of its kinds: a block's definition, an item's
/// merge rules. A host implements it for each type it keeps, and stores values in the
/// unit's [`UnitExt`].
///
/// The incremental build reuses a body's check while the mod's signatures keep their
/// shape, so what the data declares must reach [`KindData::shape`]: anything left out
/// there is a change a rebuild can miss.
pub trait KindData: Any + Clone + PartialEq + fmt::Debug + Send + Sync {
    /// Feed what the data declares to `what`, and the source places it holds to
    /// `places`: a change to `what` checks every body of the mod again; a change to
    /// `places` only the checks that kept a place outside their own body.
    fn shape(&self, what: &mut dyn Hasher, places: &mut dyn Hasher);

    /// The type key of the unit's type, when the data names one (Manifold's block's
    /// definition key): what a found unit of a per-handle kind is asked whether it is
    /// one by [X5]. `None` by default.
    fn handle_key(&self) -> Option<&str> {
        None
    }

    /// What the host takes of it when the mod loads and keeps until a restart, as a
    /// word with no spaces, given its unit's settings (Manifold's block timer, as the
    /// engine is told it): a hot reload that changes it says a restart is needed.
    /// `None` by default.
    fn load_form(&self, settings: &[crate::items::SettingSig]) -> Option<String> {
        let _ = settings;
        None
    }

    /// Whether the host's data names the unit's function `func` (by its index in
    /// [`crate::UnitSig::fns`]): the host calls it from there (Manifold's brain file
    /// naming a hook), so a build never leaves out a generic one as reached only
    /// through its copies ([`crate::instances::left_out`]). `false` by default.
    fn names_fn(&self, func: usize) -> bool {
        let _ = func;
        false
    }

    /// Make this the data a dependent keeps of a dependency's `pub` unit: its code and
    /// host data stay with its mod, and `key` is the type key the dependency's surface
    /// names ([`crate::interface::handle_key`]). Unchanged by default.
    fn for_dependent(&mut self, key: Option<&str>) {
        let _ = key;
    }
}

/// [`KindData`] behind a box: what [`UnitExt`] holds.
trait Erased: Any + fmt::Debug + Send + Sync {
    fn clone_box(&self) -> Box<dyn Erased>;
    fn same(&self, other: &dyn Erased) -> bool;
    fn shape_dyn(&self, what: &mut dyn Hasher, places: &mut dyn Hasher);
    fn handle_key_dyn(&self) -> Option<&str>;
    fn for_dependent_dyn(&mut self, key: Option<&str>);
    fn names_fn_dyn(&self, func: usize) -> bool;
    fn load_form_dyn(&self, settings: &[crate::items::SettingSig]) -> Option<String>;
    fn type_name(&self) -> &'static str;
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: KindData> Erased for T {
    fn clone_box(&self) -> Box<dyn Erased> {
        Box::new(self.clone())
    }

    fn same(&self, other: &dyn Erased) -> bool {
        other.as_any().downcast_ref::<T>() == Some(self)
    }

    fn shape_dyn(&self, what: &mut dyn Hasher, places: &mut dyn Hasher) {
        self.shape(what, places);
    }

    fn handle_key_dyn(&self) -> Option<&str> {
        self.handle_key()
    }

    fn for_dependent_dyn(&mut self, key: Option<&str>) {
        self.for_dependent(key);
    }

    fn load_form_dyn(&self, settings: &[crate::items::SettingSig]) -> Option<String> {
        self.load_form(settings)
    }

    fn names_fn_dyn(&self, func: usize) -> bool {
        self.names_fn(func)
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The data a host keeps on one unit, at most one value of each type, in the order it
/// was first stored. Empty for a unit no host data is kept on.
#[derive(Debug, Default)]
pub struct UnitExt(Vec<Box<dyn Erased>>);

impl UnitExt {
    /// The unit's value of type `T`, if one is stored.
    pub fn get<T: KindData>(&self) -> Option<&T> {
        self.0.iter().find_map(|d| d.as_any().downcast_ref::<T>())
    }

    /// The unit's value of type `T`, to change.
    pub fn get_mut<T: KindData>(&mut self) -> Option<&mut T> {
        self.0
            .iter_mut()
            .find_map(|d| d.as_any_mut().downcast_mut::<T>())
    }

    /// Store `value`, in place of the unit's value of its type if it has one.
    pub fn insert<T: KindData>(&mut self, value: T) {
        match self.get_mut::<T>() {
            Some(have) => *have = value,
            None => self.0.push(Box::new(value)),
        }
    }

    /// The type key the first value that names one gives ([`KindData::handle_key`]).
    pub fn handle_key(&self) -> Option<&str> {
        self.0.iter().find_map(|d| d.handle_key_dyn())
    }

    /// Make every value the data a dependent keeps of a dependency's unit, whose
    /// surface names type key `key` ([`KindData::for_dependent`]).
    pub fn for_dependent(&mut self, key: Option<&str>) {
        for d in &mut self.0 {
            d.for_dependent_dyn(key);
        }
    }

    /// What the first value that names one takes at load ([`KindData::load_form`]).
    pub fn load_form(&self, settings: &[crate::items::SettingSig]) -> Option<String> {
        self.0.iter().find_map(|d| d.load_form_dyn(settings))
    }

    /// Whether any value names the unit's function `func` ([`KindData::names_fn`]).
    pub fn names_fn(&self, func: usize) -> bool {
        self.0.iter().any(|d| d.names_fn_dyn(func))
    }

    /// Whether nothing is stored.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Feed every value's shape ([`KindData::shape`]), each after its type, in the
    /// order stored.
    pub fn shape(&self, what: &mut dyn Hasher, places: &mut dyn Hasher) {
        for d in &self.0 {
            what.write(d.type_name().as_bytes());
            d.shape_dyn(what, places);
        }
    }
}

impl Clone for UnitExt {
    fn clone(&self) -> Self {
        UnitExt(self.0.iter().map(|d| d.clone_box()).collect())
    }
}

impl PartialEq for UnitExt {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| a.same(&**b))
    }
}

impl Eq for UnitExt {}

#[cfg(test)]
#[path = "../tests/src/kinds_test.rs"]
mod tests;
