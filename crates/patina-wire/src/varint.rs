//! The two number primitives every other row is built from: the varint and zigzag.

/// The most bytes a varint takes: a `u64` in groups of seven bits.
pub const MAX_VARINT_LEN: usize = 10;

/// The most bytes an enum's case takes: a `u32` varint.
pub const CASE_MAX_LEN: usize = 5;

/// The bytes a float takes.
pub const FLOAT_LEN: usize = 8;

/// The bytes a bool takes.
pub const BOOL_LEN: usize = 1;

/// The bytes an optional value's tag takes.
pub const TAG_LEN: usize = 1;

/// The case an enum without values writes for none, as its `T?`: `u32::MAX`, a
/// case no enum has. On the wire, `ff ff ff ff 0f`.
pub const NONE_CASE: u32 = u32::MAX;

/// A signed number as the unsigned one a varint carries: 0, -1, 1, -2, 2 … as 0,
/// 1, 2, 3, 4 …, so a small number of either sign takes few bytes.
pub const fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

/// [`zigzag`]'s inverse.
pub const fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}
