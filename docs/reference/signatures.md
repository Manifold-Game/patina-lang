# Signatures

A call between mods carries its values as bytes ([Value encoding](value-encoding.md)),
which mean something only if caller and callee agree on the function's types. They agree
by its **signature**: a 64-bit hash of the function's name and its types spelled out.
The host compares the caller's with the callee's when it loads them and refuses a
caller built against another one. Any producer, Patina's compiler or another language's
toolchain, computes the same number from the same function, by the rules on this page.

The `patina-wire` crate computes it for Rust (`patina_wire::signature::Signature`, with
`patina_wire::Spell` giving a Rust type's spelling), and Patina's compiler spells its
own types by the same grammar (`patina_link::wire::spell`).

## The hash

The signature is **FNV-1a, 64-bit**, over the UTF-8 bytes of the signature's text:

```text
hash = 0xcbf2_9ce4_8422_2325                  (the offset basis)
for each byte b of the text:
    hash = hash XOR b
    hash = hash × 0x0000_0100_0000_01b3 mod 2⁶⁴   (the prime)
```

The same hash names other things on a host (Manifold keys its type ids and function ids
by it), so `patina_wire::signature::fnv1a` is the one implementation.

## The text

```text
signature    = "fn " name "(" [ type { "," type } ] ")->" type [ " fails " type ]
type         = core | struct | plain-enum | payload-enum | optional | list | map | host
core         = "int" | "float" | "bool" | "string" | "text" | "nothing"
             | "time" | "angle" | "distance" | "speed" | "acceleration" | "spin" | "rate"
struct       = "struct " Name "{" [ field { "," field } ] "}"
field        = name ":" type
plain-enum   = "enum " Name "{" case { "," case } "}"
payload-enum = "enum " Name "{" case "(" [ field { "," field } ] ")"
                          { "," case "(" [ field { "," field } ] ")" } "}"
optional     = type "?"
list         = "[" type "]"
map          = "[" type ":" type "]"
host         = the host's spelling of its own type
```

- **The function's name** is its own name as declared, without its unit's or mod's
  (`deposit`, not `Purse.deposit`).
- **The result** is always spelled: a function that gives nothing gives `nothing`.
- **` fails E`** follows only for a function that can fail; one that can't has nothing
  after its result.
- **A struct or an enum** is spelled by its name as its own mod declares it, without a
  qualifier (`Order`, not `shop.Order`), and its structure all the way down: a struct's
  fields by name and type in declaration order, an enum's cases by name in order. So
  adding a field or a case, renaming one or reordering them changes the signature, as it
  changes the bytes.
- **An enum none of whose cases carries values** lists its cases bare (`enum
  Weather{sun,rain}`). **One with a case that carries values** gives every case its
  parentheses, empty for a case without values (`enum BuyError{sold_out(),too_poor(need:int)}`).
  The two are written differently on the wire too: only the first has a niche.
- **No spaces** but the one after `fn`, `struct` and `enum`, and the ones around
  `fails`, unless a host's spelling has its own.
- **A quantity** is spelled by its kind (`time`), whatever unit a script wrote.

### Host types

A host type is spelled by its name in the host's prelude (`Entity`, `BlockPos`). Some
types are the host's to spell, by its own rules; Manifold's, for example:

| Type | Manifold spells it |
|---|---|
| a conserved amount, as a parameter, the result or the error | `amount <kind's key>`: `amount cash:gold` |
| a thing of trait `T` | `thing <mod>::<T>`, the trait's key |
| a value of trait `T` | `trait <mod>::<T>` |

A host documents its rules with its call ABI (Manifold's is to be
`docs/call-abi.md` in patina-manifold). The function ids a call names, `<mod>::<Component>.<fn>` hashed the
same way, are Manifold's call ABI too, not the core's.

## Examples

Each is pinned by `crates/patina-wire/tests/signature.rs`.

| Function | Text | Signature |
|---|---|---|
| `fn add(a: int, b: int) -> int` | `fn add(int,int)->int` | `0x4ce94bb8fe97283f` |
| `fn deposit(coins: Gold)` on Manifold, `Gold` an amount of kind `cash:gold` | `fn deposit(amount cash:gold)->nothing` | `0x4573661e1b483839` |
| `fn buy(o: Order) -> int fails BuyError` | `fn buy(struct Order{item:string,count:int})->int fails enum BuyError{sold_out(),too_poor(need:int)}` | `0xee96b649f8236eda` |
| `fn weather() -> Weather?` | `fn weather()->enum Weather{sun,rain}?` | `0xaa8d45d6963fc115` |
| `fn tally(counts: [string: int]) -> [int]` | `fn tally([string:int])->[int]` | `0x3b0c101e9aefe596` |

In Rust:

```rust
use patina_wire::signature::Signature;

let sig = Signature::new("add").param_of::<i64>().param_of::<i64>().returns_of::<i64>();
assert_eq!(sig.text(), "fn add(int,int)->int");
assert_eq!(sig.hash(), 0x4ce9_4bb8_fe97_283f);
```
