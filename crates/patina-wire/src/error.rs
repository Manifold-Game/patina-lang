//! What can be wrong with bytes being read.

use core::fmt;

/// Why bytes are not a value of the type being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The bytes ended inside a value.
    End,
    /// A varint longer than ten bytes, or past 64 bits.
    Varint,
    /// A number outside the Rust type it is read into (an `int` past `i32` for an
    /// `i32`, a case past `u32`).
    OutOfRange,
    /// An enum's case that no case of the enum has.
    UnknownCase(u32),
    /// Text that is not UTF-8.
    Utf8,
    /// A map naming one key twice.
    DuplicateKey,
    /// Bytes left after the value: this many.
    Trailing(usize),
    /// Bytes a host's own value type doesn't read: a `text` that isn't the host's
    /// message, on a host that translates text for each reader.
    HostValue,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::End => f.write_str("the bytes end inside a value"),
            Error::Varint => f.write_str("a varint runs past ten bytes or 64 bits"),
            Error::OutOfRange => f.write_str("a number is out of the type's range"),
            Error::UnknownCase(c) => write!(f, "the enum has no case {c}"),
            Error::Utf8 => f.write_str("text that is not UTF-8"),
            Error::DuplicateKey => f.write_str("a map names one key twice"),
            Error::Trailing(n) => write!(f, "{n} bytes are left after the value"),
            Error::HostValue => f.write_str("the bytes are no value of the host's type"),
        }
    }
}

impl core::error::Error for Error {}
