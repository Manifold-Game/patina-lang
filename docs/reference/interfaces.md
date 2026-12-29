# Interfaces

A mod's **interface** is what a mod that depends on it reads of it: its `pub`
declarations, written as Patina text, with no code. A Patina build writes it into the
component, in the custom section `patina:interface`; a mod with no code (a contract mod)
ships the same text as `interface.pta` beside its `mod.toml`. A dependent is checked
against it and nothing else of the dependency ([Modules](modules.md#building-against-another-mod)).

The format is open: another toolchain (a Rust mod's `cargo mod`) writes the same text for
the mods it builds, and Patina mods call them with full checking. This page is the format,
version 4, for anyone writing one.

## The header

The first line names the format and who wrote the rest:

```text
patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts
```

| Part | Says |
|---|---|
| `patina-interface 4` | the format and its version |
| `producer=<tool>/<version>` | the tool that wrote it. Diagnostics about the interface name it ("declared by cargo-mod 0.3.1"); grading a release treats every producer alike |
| `edition=<edition>` | the language edition the declarations are written in: `2026` |
| `ns=<namespace>` | the namespace the mod keys what it declares in: its `mod.toml`'s, or its id |

Every key is required, each once, in any order, and no other key is read. A header that
breaks one of these rules is refused (P0239), and so is an edition the compiler doesn't
read. Version 4 is the only version a compiler reads; any other is refused (P0239).
Version 4 writes a trait of values as `value trait` (see below); version 3 left it for
each dependent to work out, which two dependents could do differently.

## The declarations

After the header, the text is Patina declarations, as a script writes them, without
bodies:

```text
patina-interface 4 producer=patina/0.4.0 edition=2026 ns=belts
pub enum Speed { slow, fast }
pub enum Jam { full, stuck }

pub struct Load {
    weight: int
    label: string = ""
}

pub value trait Weighs {
    fn weight() -> int
    @default fn heavy() -> int
    event tipped(by: int)
}

pub struct Crate: Weighs {
    grams: int
}

pub unique struct Ticket {
    n: int
}

pub actor Belt {
    pub let length = 4
    pub event jammed(at: int)
    @computes_only pub fn speed() -> Speed
    pub fn carry(load: Load) fails Jam
    @waits pub fn settle()
}
```

- A **unit** (the toy's `actor`, Manifold's `component` and `block`, a host's kind) is
  written with the kind word its host declares, its `pub` settings, `pub` events and
  `pub fn`s. A function is its signature: no `{ }` body, no `=> value`.
- **Structs and enums** are written whole: a struct's fields and their defaults, an
  enum's cases. A unique struct is `pub unique struct`.
- **Traits** are written whole: `value` before `trait` for a value trait (one structs
  offer, whose parameters hold a struct's value), each function's signature,
  `@default` before one the trait gives a body, and its events (`event tipped(by:
  int)`). Every dependent reads the trait's kind from here, as the declaring mod does:
  a struct of any mod offers only a value trait (P0436). A unit or a struct that offers
  one names it (`pub actor Door: Opens`, `pub struct Crate: Weighs`); a struct's
  functions are left out, as a unit's code is.
- **Another mod's types, traits and units** are named by their mod (`pub fn at() ->
  shapes.Pos`), never by the bare name or the `import … as` the mod's own files use: the
  reader has none of those imports, and may have a type of the name itself. A mod that
  depends on this one depends on `shapes` too (P0608 at the declaration, when it doesn't).
- `deprecated("why")` before a declaration is kept: a dependent's use of it warns.
- A per-handle unit's type key is a mark before it: `@key(belts:conveyor)`.

## Marks

A mark says what a declaration does beyond its signature. It is written before the
declaration, on its line or the line above: `@` and a word, and for some a list in
brackets.

| Mark | On | Says |
|---|---|---|
| `@computes_only` | a function | it changes nothing, nor does anything it calls: code that may only compute can call it |
| `@default` | a trait's function | the trait gives it a body. An offerer may leave it out, and a call of it on one that does runs the body in the trait's own mod, with the offerer as its receiver |
| `@waits` | a function | it waits, so a call of it waits with it; a caller that can't wait is refused, and so is a call from another mod on a host whose calls between mods can't pause (P0980) |
| `@key(ns:name)` | a per-handle unit | the type key a dependent asks a found unit by |
| `@reads(…)`, `@changes(…)` | a function, in a released interface | what it reads and changes; for readers, never checked against |

A host adds its own in its profile (Manifold's `@predicted`: the function runs on the
client too). A word no core mark nor the host's is refused (P0238), whoever wrote the
interface, so a misspelt mark is never read as nothing. Marks are written only in an
interface: a mod's own scripts don't write them (P0234), since the build works each out
of the code.

## Notes

Two lines are comments a dependent's checker reads, written by Patina; another toolchain
leaves them out:

- `// internal fn name`, inside a unit: the unit has an `internal fn` of that name. A
  dependent can't call it (P0230), and a release that makes a `pub fn` internal is graded
  breaking.
- `// viewers Unit.var`, after the declarations: the var is synced only to the players
  a screen was opened for, so a dependent's screen that shows it is refused.

## What another toolchain may write

An interface whose producer isn't `patina` declares what its mod offers across the
[value encoding](value-encoding.md), and says it as a Patina mod's interface does. A
dependent reads every producer's interface alike: what follows is the whole of the
difference.

| Declaration | From another toolchain | Why |
|---|---|---|
| a conserved kind, and a function that takes or gives a conserved amount | read as from Patina | the host keeps an amount: it crosses as the handle the run holds it by, and the host's ledger keeps its count ([host-run handles](value-encoding.md#host-run-handles)) |
| a host's unique value (Manifold's item stack) | read as from Patina | the host keeps it, as it does an amount |
| a function marked `@waits` | read as from Patina | a call of it waits, as a call of a Patina mod's does. A host whose calls between mods can't pause refuses the call where the dependent makes it (P0980), whoever built the callee |
| a unit that offers a trait | checked as a Patina offer is (P0425 to P0428): it may leave out a function the trait gives a default | a call through the trait goes to the offering mod, and a call of a default it leaves out runs in the trait's mod, with the offerer as its receiver |
| a trait, its kind (`value trait`), its defaults and its events | read as from Patina | a default runs in the trait's mod, whoever offers the trait ([Traits](items.md#traits)); an event is raised by an offerer and heard on whatever offers the trait |
| a `pub event` of a unit | read as from Patina | its values are written as a call's arguments are |
| a unique struct, or a function that takes or gives one | read as from Patina | it crosses as its bytes, and its ownership with them: the side that holds it keeps its rule (never copied, never lost) in its own code, as Patina's checker does in a Patina mod's |
| a struct that offers a trait | checked as a Patina offer is: only a value trait (P0436) | a call through the trait on a value of it runs in the struct's own mod, which the host asks for it |
| code: a function's body, a handler | refused (P0239) | an interface declares; the code runs on its own side |

A trait's shape, what an offerer and a caller agree on, is hashed by the rule in
[Signatures](signatures.md#trait-shapes), so another toolchain computes the one a Patina
mod does.

Each refusal is told at the declaration, in the dependency's interface file, and names its
producer. A dependent's own uses of what is refused fail as uses of what isn't there.

A dependency with no interface at all (a component built before interfaces were, or by a
tool that writes none) still loads, and `if mod name { … }` still asks whether it is
there, but nothing of it can be named: each use is refused (P0233), and the rest of the
dependent checks as usual.

## Checking an interface

`patina interface check <file> [--mod <id>]` reads an interface file as a mod that
depends on it would, on the host the command carries, and prints each mistake at its
place in the file. The mod's id is `--mod`'s, else the file's name. Run it in the tests of
the tool that writes the interface.

A hand-written interface for a mod built in Rust, which the toy host's `patina` checks
clean:

```text
patina-interface 4 producer=cargo-mod/0.3.1 edition=2026 ns=belts
/// How fast a belt runs.
pub enum Speed { slow, fast }
pub enum Jam { full, stuck }

pub struct Load {
    weight: int
    label: string = ""
}

pub actor Belt {
    /// Its speed now.
    @computes_only pub fn speed() -> Speed
    /// Put a load on the belt.
    pub fn carry(load: Load) fails Jam
    pub event jammed(at: int)
}
```

```text
$ patina interface check belts.pta
belts.pta: the interface of `belts` reads clean
```

## The grammar

An interface is a [file](../grammar.md) of `item`s, each a `pub` declaration with no
code. The lines the format adds to the language's grammar:

```ebnf
interface    = header NL { item } ;
header       = 'patina-interface' version { ' ' key '=' value } ;   (* version 4: producer, edition, ns *)
prefixes     = { deprecated | mark } ;                              (* before an item or a member *)
mark         = '@' name [ '(' { any token except ')' } ')' ] ;
```
