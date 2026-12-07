//! The bytes a host fires an event with: its values, in order, as the module reads
//! them ([`crate::wire`], postcard).

use patina_sema::Ty;

/// An event's values as the bytes a generic host's `fire` export takes
/// (`guest.fire`), written in the order the event declares them (`surface.events`).
///
/// ```
/// use patina_link::generic::Payload;
/// // `"knock": { "values": [ { "name": "times", "type": "int" },
/// //                         { "name": "who", "type": "string" } ] }`
/// let bytes = Payload::new().int(3).string("ada").into_bytes();
/// assert_eq!(bytes, [6, 3, b'a', b'd', b'a']);
/// ```
///
/// A whole number is a zigzag varint, a float or a quantity (`time`, `distance`, in
/// its unit as a script writes it: seconds, metres) eight little-endian bytes, a
/// bool one byte, a string its length (a varint) and its UTF-8 bytes, and a case of
/// an enum without values its index among the enum's cases (a varint). An event
/// with no values is fired with no bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Payload {
    bytes: Vec<u8>,
}

impl Payload {
    /// No values yet.
    pub fn new() -> Payload {
        Payload::default()
    }

    /// A whole number (`int`).
    pub fn int(mut self, v: i64) -> Payload {
        self.varint(((v << 1) ^ (v >> 63)) as u64);
        self
    }

    /// A float (`float`), or a quantity in its unit.
    pub fn float(mut self, v: f64) -> Payload {
        self.bytes.extend_from_slice(&v.to_le_bytes());
        self
    }

    /// A `bool`.
    pub fn bool(mut self, v: bool) -> Payload {
        self.bytes.push(u8::from(v));
        self
    }

    /// A `string`.
    pub fn string(mut self, v: &str) -> Payload {
        self.varint(v.len() as u64);
        self.bytes.extend_from_slice(v.as_bytes());
        self
    }

    /// A case of an enum without values, by its index among the enum's cases as
    /// the prelude declares them.
    pub fn case(mut self, index: u32) -> Payload {
        self.varint(u64::from(index));
        self
    }

    /// The bytes written so far.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The bytes, to hand to `fire`.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    fn varint(&mut self, mut v: u64) {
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
}

/// Whether a host's event may carry a value of `ty`: what [`Payload`] writes.
pub(super) fn carries(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Float
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Bool
            | Ty::Str
            | Ty::Enum(_)
    )
}
