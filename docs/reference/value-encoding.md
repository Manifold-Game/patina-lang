# Value encoding: patina-wire 1

How a Patina value is written as bytes when it leaves a mod's code: the arguments, the
result and the error of a call between mods, and the values of an event a host fires at
a script. This page is the specification, **patina-wire 1**, for anyone who writes or
reads those bytes outside Patina: a Rust mod a Patina mod calls, a mod a Rust mod calls,
or a host. The `patina-wire` crate (`crates/patina-wire`) implements it for Rust, and
the compiler's own encoder is held to it (below, "Conformance").

What a function's bytes mean is agreed by its **signature**, a hash of its name and its
types spelled out: [Signatures](signatures.md).

## Contents

- [Version](#version)
- [The primitives](#the-primitives)
- [The core types](#the-core-types)
- [`T?`: the niche rule](#t-the-niche-rule)
- [`fails`](#fails)
- [Host-run handles](#host-run-handles)
- [Host value types](#host-value-types)
- [Reading](#reading)
- [Conformance](#conformance)

## Version

This is version 1. The bytes carry no version: caller and callee agree by the
signature, and every Patina compiler so far writes version 1. A change to any row on
this page is a new version, never an edit of this one; the version that makes it will
say how a reader tells the two apart.

All examples are bytes in hexadecimal.

## The primitives

Every row is built from five primitives.

| Primitive | Bytes | Examples |
|---|---|---|
| **varint** | An unsigned 64-bit number in groups of seven bits, lowest group first. Each byte holds a group in its low seven bits, its top bit set when another byte follows. At most ten bytes; the tenth holds bit 63 alone. A writer writes the fewest bytes. | 0 = `00`; 1 = `01`; 127 = `7f`; 128 = `80 01`; 300 = `ac 02`; 2⁶⁴−1 = `ff ff ff ff ff ff ff ff ff 01` |
| **zigzag** | A signed 64-bit number `v` as the unsigned `(v << 1) ^ (v >> 63)` (an arithmetic shift), written as a varint: 0, −1, 1, −2, 2 … become 0, 1, 2, 3, 4 …, so a small number of either sign takes few bytes. | 0 = `00`; −1 = `01`; 1 = `02`; −2 = `03`; 2 = `04`; 63 = `7e`; −64 = `7f`; 64 = `80 01` |
| **float** | An IEEE 754 double, eight bytes, little-endian. | 1.5 = `00 00 00 00 00 00 f8 3f`; −2.0 = `00 00 00 00 00 00 00 c0` |
| **byte** | One byte. | |
| **bytes** | A length as a varint, then that many bytes. | |

## The core types

A value is written as its type's row says, with nothing between values and nothing
after the last: the bytes have no type tags, no field names and no padding. A reader
knows the type from the signature.

| Patina type | Bytes | Example |
|---|---|---|
| `int` | zigzag | `5` = `0a`; `-3` = `05`; `i64::MAX` = `fe ff ff ff ff ff ff ff ff 01`; `i64::MIN` = `ff ff ff ff ff ff ff ff ff 01` |
| `float` | float | `1.5` = `00 00 00 00 00 00 f8 3f` |
| a quantity: `time`, `angle`, `distance`, `speed`, `acceleration`, `spin`, `rate` | float, in the kind's base unit ([Lexical structure](lexical.md#quantities): seconds, radians, metres …) | `2.5s` = `00 00 00 00 00 00 04 40` |
| `bool` | byte: `01` true, `00` false | `true` = `01` |
| `string` | bytes: its length in bytes, then its UTF-8 | `"ada"` = `03 61 64 61`; `""` = `00`; `"é"` = `02 c3 a9` |
| `text` | its length in bytes, then the text: on a host that translates text for each reader, the host's message in its own wire form (Manifold: a postcard `LocalizedText`, a catalog key and its named arguments); elsewhere its words' UTF-8, as a `string` | the toy's `"hi"` = `02 68 69` |
| `nothing` | no bytes | a function that gives nothing answers no bytes at all |
| a struct | each field in declaration order, nothing else | `struct Order { item: string, count: int }`, `Order { item: "rope", count: 2 }` = `04 72 6f 70 65 04` |
| an enum none of whose cases carries values | the case's position among the enum's cases, from 0, as a varint | `enum Weather { sun, rain }`: `.sun` = `00`, `.rain` = `01` |
| an enum one of whose cases carries values | the case's position as a varint, then that case's values in order, and no other case's | `enum BuyError { sold_out, too_poor(need: int) }`: `.sold_out` = `00`; `.too_poor(need: 5)` = `01 0a` |
| `[T]` | its length (how many items) as a varint, then each item | `[1, 2, 3]` = `03 02 04 06`; `[]` = `00` |
| `[K: V]` | its length as a varint, then each entry's key and value, in the map's order (the order the entries were put in) | `["a": 1]` = `01 01 61 02` |
| `T?` | by [the niche rule](#t-the-niche-rule): a tag byte then the value, or `T` alone | `int?`: `5` = `01 0a`, `none` = `00` |
| a call's arguments | each argument in order, as a struct's fields | `add(2, -3)` = `04 05` |
| a call's result | its value; a function that can fail answers as [`fails`](#fails) says | |

Rows nest: a list of optional ints, `[1, none]` as `[int?]`, is `02 01 02 00`.

A list's item takes a byte or more. A type whose values take none (`nothing`, a struct
with no fields, or one whose fields are all such) is no list's item, so the items of a
list never outnumber the bytes after its length; a map's key always takes a byte. A
Patina mod can't hand such a list to another mod (the checker refuses it where the
value would cross), and a reader refuses one ([Reading](#reading)), so a read is
bounded by the bytes it is given.

A Rust type stands for each row as the `patina-wire` crate's table says: `i64` for
`int`, `f64` for `float`, `String`, `Vec<T>`, `BTreeMap<K, V>`, `Option<T>`, and
`#[derive(Wire)]` structs and enums, whose declaration order is the order here.

## `T?`: the niche rule

A `T?` is written one of two ways, chosen by `T` alone:

1. **`T` has a niche**: a value of `T`'s encoding that no value of `T` takes. Then a
   `T?` is written as `T` when it holds a value, and as the niche when it is `none`. No
   tag byte. In version 1 the niches are:
   - an enum none of whose cases carries values: the case `4294967295` (`u32::MAX`),
     written `ff ff ff ff 0f`. `Weather?`: `.rain` = `01`, `none` = `ff ff ff ff 0f`.
   - a host type its host gives a niche (below, [Host-run handles](#host-run-handles)):
     Manifold's placed thing, team and item id, whose `none` is the varint `00`.
2. **Any other `T`**: a tag byte, `01` when a value follows and `00` when `none`, then
   the value when there is one. This takes in an enum one of whose cases carries
   values: `BuyError?` holding `.sold_out` is `01 00`, and `none` is `00`.

A `T??` doesn't exist in Patina. A Rust `Option<Option<T>>` is written by the rule
twice: the outer is always tagged, since a `T?` has no niche.

## `fails`

A function that can fail (`fn buy(o: Order) -> int fails BuyError`) answers either its
result or its error. The bytes are the one value's row alone: the result's when it
succeeds (`7` = `0e`), the error's when it fails (`.too_poor(need: 5)` = `01 0a`).
Which one they are travels beside the bytes, never in them: the call that carries them
says so. On Manifold the reply's length is flagged with its top bit (`FAILED_BIT`, the
dispatch's `failed(bytes)`); another host's call carries the flag its own way. A
function that can't fail answers its result's bytes alone.

## Host-run handles

Some values only a Patina run can keep their promises for, so they cross as a handle
the run holds them by, a varint, and the callee holds the value from then on:

| Value | Bytes |
|---|---|
| a conserved amount | the handle, a varint: handle 3 = `03` |
| a unique value of the host's (Manifold's item stack) | the handle, then the rest of the parts its `wire` declares ([Host value types](#host-value-types)) |

**Any producer may take or give one.** The host keeps what a handle stands for: its
ledger counts an amount and holds a unique value of its own, and it refuses a handle the
run doesn't hold, so a mod built in another language holds the handle and works the
value through the host's own operations (merge, split, burn, put) as a Patina mod's
code does. A unique *struct* is plain bytes, written as a struct's are: handing one over
moves it, and the side that holds it keeps its rule in its own code (Patina's checker in
a Patina mod; a type that can't be copied in a Rust one), so any producer may declare
one ([Interfaces](interfaces.md#what-another-toolchain-may-write)).

What a host's handle types are written as is the host's, from the roles the core gives
them:

| Role (`surface.types`) | Bytes |
|---|---|
| a carrier (`"Entity": "carrier"`) | its handle, then its lasting id: two varints |
| a narrowed carrier (`"Player": "narrowed"`) | five varints: its peer, its lasting id's high and low halves, its body's handle and lasting id |
| `placed` (a placed thing, a team), and a `handle` type the profile names in `"crossing"` (Manifold's `ItemId`) | its value as a varint; niche `00` |
| `asset` | its key, as a `string` |
| a thing (a trait's carrier, Manifold's entity or block cell) | the host's reference to it (Manifold: an enum, `00` an entity's handle, offer and lasting id; `01` a block cell's handle, offer, world and zigzagged `x`, `y`, `z`) |
| a trait value | its struct's name as a `string`, then its bytes as **bytes**; crossing to another mod on a host that keys them (Manifold, and a generic host with `guest.mods.call-struct`), the name is keyed by the struct's mod, `<namespace>::<Name>`, and the bytes are the fields after their length |

A thing is a reference, which any producer reads and writes. A trait value's
functions run in its struct's own mod, whoever holds it: a call through the trait on one
goes to that mod with the value's bytes as the receiver, so any producer may declare a
struct that offers a trait.

## Host value types

A host's own value type (Manifold's point, block position, item stack) is a fixed row
of machine values, its slots, which its profile declares
(`surface.types.reprs.<word>.flat`). The host declares how it is written in the same
place, as a list of **parts**, each written with a primitive over one slot or, for
text, two:

| Part | Slots | Bytes |
|---|---|---|
| `"int"` | one `i64` | zigzag |
| `"float"` | one `f64` | float |
| `"bool"` | one `i32` | byte |
| `"varint"` | one `i32` or `i64`, unsigned | varint |
| `"handle"` | one `i32` or `i64` | varint; a [host-run handle](#host-run-handles) |
| `"text"` | two `i32`: address and length | bytes |

The parts cover the slots exactly, in order, and the profile is refused when they
don't. Manifold's profile declares:

```json
"point":    { "name": "Point",    "flat": ["f64", "f64", "f64"],        "wire": ["float", "float", "float"] },
"blockpos": { "name": "BlockPos", "flat": ["i64", "i64", "i64"],        "wire": ["int", "int", "int"] },
"stack":    { "name": "Stack",    "flat": ["i32", "i32", "i32", "i64"], "wire": ["handle", "text", "int"] }
```

So a point `(1.5, 0, -2)` is `00 00 00 00 00 00 f8 3f`, `00 00 00 00 00 00 00 00`,
`00 00 00 00 00 00 00 c0`; a block position `(1, -1, 64)` is `02 01 80 01`; an item
stack held by handle 3, of kind `"cash:gold"`, 5 of it, is `03 09 63 61 73 68 3a 67 6f
6c 64 0a`. A type whose layout declares a `wire` crosses a call between mods (a
`unique` one is handed over, as a host-run handle); one that declares none doesn't.

A code generator for another language reads the parts from the host's profile, and the
`patina-wire` crate names them (`patina_wire::host::Part`). The core's encoder reads
them too: it knows no host's types by name.

## Reading

A reader:

- reads a varint of at most ten bytes, and may refuse one longer or past 64 bits (the
  crate does). A writer never writes one; Patina's own reader stops at ten bytes.
  Varints with needless high zero groups (`80 00` for 0) are read as their value.
- reads a bool or a tag byte other than `00` as true (Patina's reader does; the crate
  does too). A writer writes `00` or `01`.
- refuses an enum's case past its last case (the crate: `UnknownCase`).
- refuses a length longer than the bytes left after it, of a text, a list or a map
  (the crate: `End`): a text's bytes, a list's items and a map's entries each take a
  byte or more.
- reads text as UTF-8; Patina writes only UTF-8.
- may refuse a map that names one key twice (the crate does, `DuplicateKey`).
- may refuse bytes left after the last value (the crate's `from_bytes` does).

## Conformance

- **Goldens.** `crates/patina-wire/tests/golden.rs` pins the bytes of every example on
  this page. Changing one is changing the version.
- **The compiler agrees.** The core's encoder and decoder (`patina-link`'s `wire`
  module, which writes and reads these rows in a mod's generated code) are built from
  this page's primitives, and `crates/patina-link/tests/wire_agrees.rs` runs that code
  on random values of every core type and of host layouts of every part, against the
  crate, in both directions.
