//! [`Wire`] for Rust's own types: the specification's core rows.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{Error, Reader, Wire, Writer};

/// Every Rust integer that fits in an `i64` is a Patina `int`: a zigzag varint,
/// whatever its sign. Unlike postcard, an unsigned one is zigzagged too, so a `u32`
/// and an `i64` holding 5 write the same byte.
macro_rules! int {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn encode(&self, w: &mut Writer) {
                w.int(i64::from(*self));
            }
            fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
                <$t>::try_from(r.int()?).map_err(|_| Error::OutOfRange)
            }
        }
    )*};
}

int!(i8, i16, i32, u8, u16, u32);

impl Wire for i64 {
    fn encode(&self, w: &mut Writer) {
        w.int(*self);
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        r.int()
    }
}

impl Wire for f64 {
    fn encode(&self, w: &mut Writer) {
        w.float(*self);
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        r.float()
    }
}

impl Wire for bool {
    fn encode(&self, w: &mut Writer) {
        w.bool(*self);
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        r.bool()
    }
}

impl Wire for String {
    fn encode(&self, w: &mut Writer) {
        w.text(self);
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        r.text().map(String::from)
    }
}

/// `nothing`: no bytes. What a function that gives nothing answers.
impl Wire for () {
    fn encode(&self, _: &mut Writer) {}
    fn decode(_: &mut Reader<'_>) -> Result<Self, Error> {
        Ok(())
    }
}

impl<T: Wire> Wire for Box<T> {
    fn encode(&self, w: &mut Writer) {
        (**self).encode(w);
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        T::decode(r).map(Box::new)
    }
}

/// `T?`: as `T` says ([`Wire::encode_option`]): a tag byte, or `T`'s niche.
impl<T: Wire> Wire for Option<T> {
    fn encode(&self, w: &mut Writer) {
        T::encode_option(self.as_ref(), w);
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        T::decode_option(r)
    }
}

/// `[T]`: its length, then each item. An item takes a byte or more: `()`, and a
/// struct with no fields, are no list's items (a list of them longer than the bytes
/// after its length doesn't read, [`Reader::length`]).
impl<T: Wire> Wire for Vec<T> {
    fn encode(&self, w: &mut Writer) {
        w.length(self.len());
        for item in self {
            item.encode(w);
        }
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        // At most the bytes left: each item takes a byte or more ([`Reader::length`]).
        let n = r.length()?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(T::decode(r)?);
        }
        Ok(out)
    }
}

/// `[K: V]`: its length, then each entry's key and value. A Patina map keeps the
/// order its entries were put in, and writes them so; a `BTreeMap` writes them in
/// its keys' order, which a Patina reader keeps. Reading one that names a key
/// twice is [`Error::DuplicateKey`].
impl<K: Wire + Ord, V: Wire> Wire for BTreeMap<K, V> {
    fn encode(&self, w: &mut Writer) {
        w.length(self.len());
        for (k, v) in self {
            k.encode(w);
            v.encode(w);
        }
    }
    fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
        let n = r.length()?;
        let mut out = BTreeMap::new();
        for _ in 0..n {
            let k = K::decode(r)?;
            let v = V::decode(r)?;
            if out.insert(k, v).is_some() {
                return Err(Error::DuplicateKey);
            }
        }
        Ok(out)
    }
}

/// A tuple: its values in order, as a struct's fields are. Patina has no tuple
/// type; a tuple writes a function's arguments, which travel as one after another.
macro_rules! tuple {
    ($($name:ident)+) => {
        impl<$($name: Wire),+> Wire for ($($name,)+) {
            #[allow(non_snake_case)]
            fn encode(&self, w: &mut Writer) {
                let ($($name,)+) = self;
                $($name.encode(w);)+
            }
            fn decode(r: &mut Reader<'_>) -> Result<Self, Error> {
                Ok(($($name::decode(r)?,)+))
            }
        }
    };
}

tuple!(A);
tuple!(A B);
tuple!(A B C);
tuple!(A B C D);
tuple!(A B C D E);
tuple!(A B C D E F);
tuple!(A B C D E F G);
tuple!(A B C D E F G H);
