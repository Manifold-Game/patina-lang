//! The data a host keeps of a mod's assets beyond their keys and kinds
//! ([`AssetData`]): what its backend read of the mod's data files that its dialect's
//! rules check scripts against. Manifold keeps its block definitions here; the core
//! never reads them.
//!
//! [`crate::items::Assets`] holds at most one value of each type, in an
//! [`AssetExt`]. A host reading, say, the systems a Bevy app schedules writes:
//!
//! ```
//! use std::collections::BTreeSet;
//! use patina_sema::asset_ext::AssetData;
//! use patina_sema::items::Assets;
//!
//! #[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
//! struct Schedules(BTreeSet<String>);
//!
//! impl AssetData for Schedules {
//!     fn merge(&mut self, other: &Self) {
//!         self.0.extend(other.0.iter().cloned());
//!     }
//! }
//!
//! let mut assets = Assets::default();
//! assets.data_mut::<Schedules>().0.insert("update".into());
//! assert!(assets.data::<Schedules>().is_some_and(|s| s.0.contains("update")));
//! ```

use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};

/// Data a host keeps of a mod's assets: one value of each type, stored in the
/// mod's [`crate::items::Assets`]. The build compares and hashes the assets to know
/// when a mod's signatures must be checked again, so everything the data holds must
/// reach its `Eq` and `Hash`.
pub trait AssetData: Any + Clone + Default + Eq + Hash + fmt::Debug + Send + Sync {
    /// Take in what `other` holds too (the assets of a mod built with another's,
    /// [`crate::items::Assets::extend`]): `other`'s entry wins where both have one.
    fn merge(&mut self, other: &Self);
}

/// [`AssetData`] behind a box: what [`AssetExt`] holds.
trait Erased: Any + fmt::Debug + Send + Sync {
    fn clone_box(&self) -> Box<dyn Erased>;
    fn same(&self, other: &dyn Erased) -> bool;
    fn hash_dyn(&self, state: &mut dyn Hasher);
    fn merge_dyn(&mut self, other: &dyn Erased);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: AssetData> Erased for T {
    fn clone_box(&self) -> Box<dyn Erased> {
        Box::new(self.clone())
    }

    fn same(&self, other: &dyn Erased) -> bool {
        other.as_any().downcast_ref::<T>() == Some(self)
    }

    fn hash_dyn(&self, mut state: &mut dyn Hasher) {
        self.hash(&mut state);
    }

    fn merge_dyn(&mut self, other: &dyn Erased) {
        if let Some(other) = other.as_any().downcast_ref::<T>() {
            self.merge(other);
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The host data of a mod's assets: at most one value of each [`AssetData`] type,
/// by its type's name (so the order, and the hash, are the same in every run).
#[derive(Debug, Default)]
pub struct AssetExt(BTreeMap<&'static str, Box<dyn Erased>>);

impl AssetExt {
    /// The value of type `T`, if one is stored.
    pub fn get<T: AssetData>(&self) -> Option<&T> {
        self.0
            .get(std::any::type_name::<T>())
            .and_then(|d| d.as_any().downcast_ref::<T>())
    }

    /// The value of type `T`, to change: stored empty first if there is none.
    pub fn get_mut<T: AssetData>(&mut self) -> &mut T {
        self.0
            .entry(std::any::type_name::<T>())
            .or_insert_with(|| Box::new(T::default()))
            .as_any_mut()
            .downcast_mut::<T>()
            .expect("one type per type name")
    }

    /// Take in every value `other` holds ([`AssetData::merge`]).
    pub fn merge(&mut self, other: &AssetExt) {
        for (name, d) in &other.0 {
            match self.0.get_mut(name) {
                Some(have) => have.merge_dyn(&**d),
                None => {
                    self.0.insert(name, d.clone_box());
                }
            }
        }
    }
}

impl Clone for AssetExt {
    fn clone(&self) -> Self {
        AssetExt(self.0.iter().map(|(n, d)| (*n, d.clone_box())).collect())
    }
}

impl PartialEq for AssetExt {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|((n, a), (m, b))| n == m && a.same(&**b))
    }
}

impl Eq for AssetExt {}

impl Hash for AssetExt {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.len().hash(state);
        for (name, d) in &self.0 {
            name.hash(state);
            d.hash_dyn(state);
        }
    }
}
