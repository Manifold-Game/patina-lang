//! [`Writer`]: the specification's primitives, appended to a byte buffer.

use alloc::vec::Vec;

use crate::varint::zigzag;

/// Bytes being written, a primitive at a time. Each method writes one row of the
/// specification; [`crate::Wire`] implementations are built from them.
///
/// ```
/// use patina_wire::Writer;
///
/// let mut w = Writer::new();
/// w.int(-2);
/// w.bool(true);
/// w.text("hi");
/// assert_eq!(w.into_bytes(), [3, 1, 2, b'h', b'i']);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// An empty buffer.
    pub fn new() -> Writer {
        Writer::default()
    }

    /// A varint: the number in groups of seven bits, lowest first, each byte's top
    /// bit set when another follows. At most ten bytes.
    pub fn varint(&mut self, mut v: u64) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.bytes.push(byte);
                return;
            }
            self.bytes.push(byte | 0x80);
        }
    }

    /// An `int`: its zigzag ([`crate::zigzag`]) as a varint.
    pub fn int(&mut self, v: i64) {
        self.varint(zigzag(v));
    }

    /// A `float`, or a quantity in its unit: eight bytes, the IEEE 754 double
    /// little-endian.
    pub fn float(&mut self, v: f64) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    /// A `bool`: one byte, 1 or 0.
    pub fn bool(&mut self, v: bool) {
        self.bytes.push(u8::from(v));
    }

    /// An enum's case, by its position among the enum's cases (from 0): a varint.
    pub fn case(&mut self, position: u32) {
        self.varint(u64::from(position));
    }

    /// A length: how many bytes of text, or items of a list or entries of a map,
    /// follow. A varint.
    pub fn length(&mut self, n: usize) {
        self.varint(n as u64);
    }

    /// An optional value's tag: one byte, 1 when the value follows, 0 when none.
    pub fn tag(&mut self, there: bool) {
        self.bytes.push(u8::from(there));
    }

    /// A `string`, or a `text` kept as words: its length in bytes, then its UTF-8
    /// bytes.
    pub fn text(&mut self, v: &str) {
        self.length(v.len());
        self.bytes.extend_from_slice(v.as_bytes());
    }

    /// Bytes as they are, with no length: for a value already encoded.
    pub fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// The bytes written so far.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}
