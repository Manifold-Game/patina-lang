//! [`Reader`]: the specification's primitives, read from a byte slice.

use crate::error::Error;
use crate::varint::{MAX_VARINT_LEN, unzigzag};

/// Bytes being read, a primitive at a time: [`crate::Writer`]'s other half.
///
/// A reader is strict where a writer can only be wrong (a varint past ten bytes,
/// text that is not UTF-8) and lenient where Patina's own reader is: a bool or a
/// tag byte other than 0 reads as true.
///
/// ```
/// use patina_wire::Reader;
///
/// let mut r = Reader::new(&[3, 1, 2, b'h', b'i']);
/// assert_eq!(r.int(), Ok(-2));
/// assert_eq!(r.bool(), Ok(true));
/// assert_eq!(r.text(), Ok("hi"));
/// assert_eq!(r.finish(), Ok(()));
/// ```
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    /// How many bytes have been read.
    pub fn position(&self) -> usize {
        self.at
    }

    /// How many bytes are left.
    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    /// The end of the value: [`Error::Trailing`] when bytes are left.
    pub fn finish(&self) -> Result<(), Error> {
        match self.remaining() {
            0 => Ok(()),
            n => Err(Error::Trailing(n)),
        }
    }

    fn byte(&mut self) -> Result<u8, Error> {
        let b = *self.bytes.get(self.at).ok_or(Error::End)?;
        self.at += 1;
        Ok(b)
    }

    /// The next `n` bytes as they are.
    pub fn raw(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.remaining() {
            return Err(Error::End);
        }
        let out = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(out)
    }

    /// A varint. One longer than ten bytes, or past 64 bits, is
    /// [`Error::Varint`].
    pub fn varint(&mut self) -> Result<u64, Error> {
        let mut v = 0u64;
        for i in 0..MAX_VARINT_LEN {
            let byte = self.byte()?;
            let low = u64::from(byte & 0x7f);
            // The tenth byte holds the 64th bit alone.
            if i == MAX_VARINT_LEN - 1 && byte > 1 {
                return Err(Error::Varint);
            }
            v |= low << (7 * i);
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(Error::Varint)
    }

    /// An `int`: a varint, unzigzagged.
    pub fn int(&mut self) -> Result<i64, Error> {
        self.varint().map(unzigzag)
    }

    /// A `float`: eight bytes, little-endian.
    pub fn float(&mut self) -> Result<f64, Error> {
        let b = self.raw(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(f64::from_le_bytes(a))
    }

    /// A `bool`: one byte, any but 0 true.
    pub fn bool(&mut self) -> Result<bool, Error> {
        Ok(self.byte()? != 0)
    }

    /// An enum's case: a varint, at most `u32::MAX` ([`crate::NONE_CASE`], none).
    pub fn case(&mut self) -> Result<u32, Error> {
        u32::try_from(self.varint()?).map_err(|_| Error::OutOfRange)
    }

    /// A length: a text's bytes, a list's items or a map's entries. Each takes a
    /// byte or more (the specification lets no type that takes none be a list's
    /// item, and a map's key always takes one), so a length longer than the bytes
    /// left is [`Error::End`], and no read of a list loops past its bytes.
    pub fn length(&mut self) -> Result<usize, Error> {
        let n = usize::try_from(self.varint()?).map_err(|_| Error::OutOfRange)?;
        if n > self.remaining() {
            return Err(Error::End);
        }
        Ok(n)
    }

    /// An optional value's tag: one byte, any but 0 meaning the value follows.
    pub fn tag(&mut self) -> Result<bool, Error> {
        self.bool()
    }

    /// A `string`, or a `text` kept as words: its length, then that many UTF-8
    /// bytes.
    pub fn text(&mut self) -> Result<&'a str, Error> {
        let n = self.length()?;
        let bytes = self.raw(n)?;
        core::str::from_utf8(bytes).map_err(|_| Error::Utf8)
    }
}
