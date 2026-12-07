//! A function's signature (`docs/reference/signatures.md`): the 64-bit FNV-1a hash
//! of `fn name(p1,p2)->ret` and, for a function that can fail, ` fails E`, each type
//! spelled by [`crate::spell`]. A caller built against one signature is refused a
//! function of another, so both sides must spell alike.
//!
//! ```
//! use patina_wire::signature::Signature;
//!
//! let add = Signature::new("add").param_of::<i64>().param_of::<i64>().returns_of::<i64>();
//! assert_eq!(add.text(), "fn add(int,int)->int");
//! assert_eq!(add.hash(), 0x4ce9_4bb8_fe97_283f);
//! ```

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::Spell;

/// FNV-1a's 64-bit offset basis: where a hash starts.
pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a's 64-bit prime.
pub const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a over `bytes`, starting from `hash`: for each byte, xor it in, then
/// multiply by [`FNV_PRIME`], wrapping. Start from [`FNV_OFFSET`]; a running hash
/// continued over more bytes is the hash of them all.
pub const fn fnv1a_from(bytes: &[u8], mut hash: u64) -> u64 {
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash
}

/// The 64-bit FNV-1a hash of `bytes`.
pub const fn fnv1a(bytes: &[u8]) -> u64 {
    fnv1a_from(bytes, FNV_OFFSET)
}

/// A function's signature, built from its name and its types' spellings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    name: String,
    params: Vec<String>,
    ret: String,
    fails: Option<String>,
}

impl Signature {
    /// A function named `name` (its own name, without its unit's or mod's) that
    /// takes nothing and gives `nothing`.
    pub fn new(name: &str) -> Signature {
        Signature {
            name: String::from(name),
            params: Vec::new(),
            ret: String::from("nothing"),
            fails: None,
        }
    }

    /// Its next parameter, spelled `spelling`.
    pub fn param(mut self, spelling: &str) -> Signature {
        self.params.push(String::from(spelling));
        self
    }

    /// Its next parameter, of Rust type `T`.
    pub fn param_of<T: Spell>(self) -> Signature {
        self.param(&T::spelling())
    }

    /// What it gives, spelled `spelling` (`nothing` until said).
    pub fn returns(mut self, spelling: &str) -> Signature {
        self.ret = String::from(spelling);
        self
    }

    /// What it gives, of Rust type `T`.
    pub fn returns_of<T: Spell>(self) -> Signature {
        self.returns(&T::spelling())
    }

    /// What it fails with, spelled `spelling`.
    pub fn fails(mut self, spelling: &str) -> Signature {
        self.fails = Some(String::from(spelling));
        self
    }

    /// What it fails with, of Rust type `E` (a `Result<T, E>`'s error).
    pub fn fails_of<E: Spell>(self) -> Signature {
        self.fails(&E::spelling())
    }

    /// The text that is hashed: `fn name(p1,p2)->ret`, then ` fails E` when it can
    /// fail. No other spaces.
    pub fn text(&self) -> String {
        let fails = match &self.fails {
            Some(e) => format!(" fails {e}"),
            None => String::new(),
        };
        format!(
            "fn {}({})->{}{fails}",
            self.name,
            self.params.join(","),
            self.ret
        )
    }

    /// The signature: [`fnv1a`] of [`Signature::text`]'s UTF-8 bytes.
    pub fn hash(&self) -> u64 {
        fnv1a(self.text().as_bytes())
    }
}
