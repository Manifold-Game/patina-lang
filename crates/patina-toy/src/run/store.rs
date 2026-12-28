//! The toy's store: what it keeps by key, outside any one run of a mod, and between
//! one `patina run` and the next (`target/store.txt`).
//!
//! A key keeps a whole number or a `saved` var's value. A script keeps whole
//! numbers itself (`store.set`, `store.get`, `store.spend`); a `saved` var is kept
//! as the bytes the module gives (`store.save`, `host.json`'s `guest.persist`),
//! which the toy keeps without reading them. Bytes that hold a whole number (a var
//! of type `int`, the version a unit's vars were kept at) are kept as the number,
//! so a script reads it with `store.get`, and a store kept before vars of other
//! types were kept still loads: a number gives a var the bytes an `int` saves
//! ([`patina_link::generic::persist::whole_number`]).

use std::collections::BTreeMap;
use std::fmt;

use patina_link::generic::persist;

/// Every key the store keeps, and what it keeps there.
pub type Store = BTreeMap<String, Kept>;

/// What the store keeps under one key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A whole number.
    Whole(i64),
    /// A `saved` var's value of another type, as the module gave it.
    Bytes(Vec<u8>),
}

impl Kept {
    /// A `saved` var's value: its whole number, when it holds one, else its bytes.
    pub fn saved(bytes: Vec<u8>) -> Kept {
        persist::whole_number_of(&bytes).map_or(Kept::Bytes(bytes), Kept::Whole)
    }
}

/// A whole number as its digits; a `saved` var's other value in words (`1.5`,
/// `true`, `"text"`), or how many bytes it is.
impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kept::Whole(v) => write!(f, "{v}"),
            Kept::Bytes(b) => f.write_str(&persist::describe(b)),
        }
    }
}

/// The whole number kept under `key`, if one is (`store.get`).
pub fn get(store: &Store, key: &str) -> Option<i64> {
    match store.get(key)? {
        Kept::Whole(v) => Some(*v),
        Kept::Bytes(_) => None,
    }
}

/// Keep the whole number `v` under `key` (`store.set`).
pub fn set(store: &mut Store, key: &str, v: i64) {
    store.insert(key.to_string(), Kept::Whole(v));
}

/// The value of the `saved` var `key` names, as the bytes the module reads
/// (`store.load`).
pub fn load(store: &Store, key: &str) -> Option<Vec<u8>> {
    Some(match store.get(key)? {
        Kept::Whole(v) => persist::whole_number(key, *v),
        Kept::Bytes(b) => b.clone(),
    })
}

/// Keep the value of the `saved` var `key` names, from the bytes the module gave
/// (`store.save`).
pub fn save(store: &mut Store, key: &str, bytes: Vec<u8>) {
    store.insert(key.to_string(), Kept::saved(bytes));
}

/// A store as `target/store.txt` writes it ([`write`]): a `key = value` line each,
/// the value a whole number or `bytes ` and the bytes in hex. A key the line would
/// misread is written in quotes ([`key_of`]). A line it can't read is left out.
pub fn read(text: &str) -> Store {
    text.lines()
        .filter_map(|l| {
            let (k, v) = match l.strip_prefix('"') {
                Some(quoted) => unquote(quoted)?,
                None => l.split_once('=').map(|(k, v)| (k.trim().to_string(), v))?,
            };
            let v = v.trim();
            let kept = match v.strip_prefix("bytes ") {
                Some(hex) => Kept::Bytes(unhex(hex)?),
                None => Kept::Whole(v.parse().ok()?),
            };
            Some((k, kept))
        })
        .collect()
}

/// `store` as `target/store.txt` keeps it, for [`read`].
pub fn write(store: &Store) -> String {
    store
        .iter()
        .map(|(k, v)| {
            let k = key_of(k);
            match v {
                Kept::Whole(n) => format!("{k} = {n}\n"),
                Kept::Bytes(b) => {
                    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
                    format!("{k} = bytes {hex}\n")
                }
            }
        })
        .collect()
}

/// `key` as its line writes it: as it is, or in quotes when the line would be read as
/// another key's (one with an `=`, a line end or a quote in it, spaces around it, or
/// nothing at all).
fn key_of(key: &str) -> String {
    let plain = !key.is_empty() && key == key.trim() && !key.contains(['=', '\n', '\r', '"']);
    if plain {
        return key.to_string();
    }
    let mut out = String::from("\"");
    for c in key.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '"' | '\\' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The key a line's `text` writes after its opening quote ([`key_of`]), and what
/// follows its `=`.
fn unquote(text: &str) -> Option<(String, &str)> {
    let mut key = String::new();
    let mut chars = text.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => {
                let v = text[i + 1..].trim_start().strip_prefix('=')?;
                return Some((key, v));
            }
            '\\' => key.push(match chars.next()?.1 {
                'n' => '\n',
                'r' => '\r',
                c => c,
            }),
            c => key.push(c),
        }
    }
    None
}

/// The bytes `hex` spells, two digits each.
fn unhex(hex: &str) -> Option<Vec<u8>> {
    let hex = hex.trim();
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
#[path = "../../tests/src/run/store_test.rs"]
mod tests;
