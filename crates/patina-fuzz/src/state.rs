//! A unit's vars read back from what a generic module keeps between runs: the bytes
//! its `save-state` export gives, as `patina_link::state` and the generic backend's
//! `keep` write them. The fifth path of the differential test reads its answers so,
//! from a component that ran on wasmtime: nothing of the module is asked but its
//! state, and the bytes are read here, by code that shares nothing with the module's
//! own decoder.
//!
//! The blob is a **record** for each unit that keeps state: the key of its name
//! (`u64`, little-endian), the length of its bytes (`u32`), then the bytes. A unit's
//! bytes are the format's name (`patina-state 3`, eight bytes), then a record for each
//! var: the key of its name, the length of the rest, the key of its saved type
//! (`u64`), and its value. A plain value is written as patina-wire writes it: an
//! `int` a zigzag varint, a `float` or a quantity eight bytes, a `bool` a varint.

use patina_link::carry::key;
use patina_link::state::MAGIC;
use patina_wire::Reader;

/// How a var's value is written in the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    /// An `int`: a zigzag varint.
    Int,
    /// A `float` or a quantity: eight bytes.
    Float,
    /// A `bool`: a varint, 0 or 1.
    Bool,
}

/// The records of `bytes`, each its key and its bytes.
fn records(mut bytes: &[u8]) -> Result<Vec<(u64, &[u8])>, String> {
    let mut out = Vec::new();
    while !bytes.is_empty() {
        let mut r = Reader::new(bytes);
        let head = r.raw(12).map_err(|e| format!("a record's head: {e}"))?;
        let k = u64::from_le_bytes(head[..8].try_into().expect("eight bytes"));
        let n = u32::from_le_bytes(head[8..].try_into().expect("four bytes")) as usize;
        let body = r
            .raw(n)
            .map_err(|e| format!("a record of {n} bytes: {e}"))?;
        out.push((k, body));
        bytes = &bytes[12 + n..];
    }
    Ok(out)
}

/// The bits of var `name` of unit `unit` in the state `blob`, its value written as
/// `plain` says, as the PIR interpreter's frames keep them (a bool as 0 or 1).
pub fn var(blob: &[u8], unit: &str, name: &str, plain: Plain) -> Result<u64, String> {
    let unit_bytes = records(blob)?
        .into_iter()
        .find(|(k, _)| *k == key(unit))
        .map(|(_, b)| b)
        .ok_or_else(|| format!("the state keeps no unit `{unit}`"))?;
    let (magic, vars) = unit_bytes
        .split_at_checked(8)
        .ok_or_else(|| format!("`{unit}`'s state is shorter than its format's name"))?;
    if u64::from_le_bytes(magic.try_into().expect("eight bytes")) != MAGIC {
        return Err(format!("`{unit}`'s state is of another format"));
    }
    let value = records(vars)?
        .into_iter()
        .find(|(k, _)| *k == key(name))
        .map(|(_, b)| b)
        .ok_or_else(|| format!("`{unit}`'s state keeps no var `{name}`"))?;
    let mut r = Reader::new(
        value
            .get(8..)
            .ok_or_else(|| format!("`{name}`'s record has no saved type"))?,
    );
    let bits = match plain {
        Plain::Int => r.int().map(|n| n as u64),
        Plain::Float => r.float().map(f64::to_bits),
        Plain::Bool => r.varint(),
    }
    .map_err(|e| format!("`{name}`'s value: {e}"))?;
    r.finish().map_err(|e| format!("`{name}`'s value: {e}"))?;
    Ok(bits)
}
