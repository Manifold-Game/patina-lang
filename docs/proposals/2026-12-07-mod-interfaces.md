# Proposal: mod interfaces any toolchain can write (2026-12-07)

**Status:** built (2026-12-07). The owner chose the `.d.ts` model on 2026-12-07; it was
built on the experimental branches as part of the agnostic-core migration (core and
patina-manifold `exp/agnostic-core`, engine `exp/agnostic-interop`). The stage log at the
end records what each stage built and what is deferred. The specifications it produced:

- [Interfaces](../reference/interfaces.md): the format (version 2), its marks, what another
  toolchain may write, and `patina interface check`;
- [The value encoding](../reference/value-encoding.md) (`patina-wire 1`) and the
  `patina-wire` crate;
- [Signatures](../reference/signatures.md): the hash and the type spelling a signature is
  hashed from;
- [How a host's mods call each other](../hosts.md#mods-that-call-each-other-across-languages);
- the engine's guide for mod authors,
  [Mixing Rust and Patina mods](https://github.com/Manifold-Game/manifold/blob/exp/agnostic-interop/docs/architecture/rust-and-patina.md).

The sections from "What exists" to "Stages" are the proposal as accepted, kept as
written: "what exists" describes the code before the work.

**Goal:** a Rust mod and a Patina mod call each other like any two dependencies, the way Godot's
GDExtension works. The hot part is its own Rust mod; Patina mods call its `pub` functions with
full checking, autocomplete and version grading. Only the Rust author ever builds Rust.

## What exists (checked 2026-12-07)

- **Interface.** It is Patina source text: the `pub` declarations, signatures only, plus marks
  written as comments (`// computes only`, `// waits`, `// key ns:block`, `// predicted`). It ships
  in a wasm custom section `patina:interface` with the header `patina-interface 1 <namespace>`,
  or as `interface.pta` beside a contract mod's `mod.toml`.
  - Code: core `patina-sema/src/interface.rs` (`of_marked`, `to_section`/`from_section`), grading
    `grade.rs`, effect lines `effects.rs`.
  - Two `// bridge(stage 4)` stubs still read Manifold's `pub block` and `pub component`.
- **A dependency with no interface is silently empty.** In patina-manifold's
  `driver.rs::read_interfaces`, every name used from it then fails as an unknown name. A Rust
  dependency gives no explanation.
- **Value encoding.** Postcard-like; code in core `patina-link/src/wire`. The only spec is that
  module's doc comment. It has no version field: the signature hash is the only agreement.
- **Ids and signatures.** FNV-1a 64 (`patina_host::fnv1a`, the same as the engine's
  `type_id_hash`).
  - Function id: `<mod>::<Component>.<fn>`.
  - Signature: the hash of `fn name(p1,p2)->ret[ fails E]`, with types spelled by
    `offers::spell`.
  - These are in patina-manifold (`xcalls.rs`, `offers.rs`) and undocumented.
- **Effects.** Manifold's `FunctionDecl` reads and writes, as part type ids, are computed by the
  compiler (patina-manifold `lib.rs`).
- **Engine (Rust).** `tools/test-mods/call-provider` hand-writes everything: postcard `u64`
  (plain varint, not Patina's zigzag), `signature: 1`, `FunctionAccess`, and names in the form
  `call-provider::add`. At load the engine checks only that the declarations agree, never a
  Patina interface.
- **Stability.** Heavy churn: 13 interface commits since 11-23, and about 20 in the wire, xcalls
  and offers since 12-04. Only 3 tests pin bytes, and none pins a hash.

## Design

### 1. The interface format is a Patina declaration file, the way TypeScript has `.d.ts`

A mod's interface stays Patina source restricted to declarations. It is the one format every
reader already understands: the checker, the language server, grading (X6), the studio and
people reading a mod. Another toolchain writes it the way a JavaScript library ships a `.d.ts`:
generated text in a small, documented subset of the language.

Changes so a second writer can rely on it:
- **Marks become syntax, not comments.** `@computes_only`, `@waits`, `@reads(...)`,
  `@changes(...)`, `@key(ns:block)`, and the host's own marks declared in its profile (Manifold's
  `@predicted`). Comments stay comments. The interface reader accepts the old comment marks for
  one format version so existing published mods keep loading.
- **Header:** `patina-interface 2 producer=<tool>/<version> edition=<e> ns=<namespace>`. The
  producer is shown in diagnostics ("declared by cargo-mod 0.3"), and grading treats every
  producer alike.
- **A documented grammar subset:**
  - `pub fn` signatures with no bodies;
  - `pub struct`/`enum`/`trait` and `pub type`;
  - events and data keys;
  - kinds the host declares, such as Manifold's components, through the profile, with no word
    hard-coded.

  The stage-4 bridges in `interface.rs` go.
- **Placement:** unchanged. A component carries the custom section, and a code-less mod
  (contract, or a Rust mod's checked-in interface) carries `interface.pta` beside `mod.toml`.
- **A dependency with no interface is an error**, with a new code: "`<dep>` ships no interface
  for Patina to read; it was built by a toolchain that doesn't write one (rebuild it with a
  current `cargo mod`)". Only its own uses fail; the rest of the mod still checks.

Considered and not chosen:
- **WIT.** It can't say `fails` on its own terms, conserved or unique values, waits, effects,
  data keys or traits with shapes, so a mod's real contract would live in side tables.
- **A JSON schema.** It would be a second type language to keep in step with Patina. Every
  Patina reader would need a translator, and people couldn't read a mod's surface.

The cost of the choice: a non-Patina toolchain must print valid Patina declarations. Printing
declarations is small and mechanical, and the core ships a checker for it (below).

### 2. The value encoding becomes a published, versioned spec

- **Write the spec** as core `docs/reference/value-encoding.md`, versioned `patina-wire 1`, with
  a byte-exact table:
  - zigzag varint ints;
  - f64 floats;
  - length-prefixed text;
  - structs in field order;
  - enum case varints;
  - list and map lengths;
  - `T?` with its niche rule;
  - `fails` as the error value flagged by the failed bit.

  Golden tests pin a vector per row, and pin the hashes.
- **Host value types are host data.** Point, block position, entity, player, thing and item
  stack are Manifold's types, and the core spec covers only core types. A host declares each of
  its value types' encodings in the surface (`surface.types[*].wire`, built from the same
  primitives). Manifold's six move from core `wire` into patina-manifold's profile and become
  data a Rust code generator can read.
- **Publish a small `patina-wire` crate** from the core: `no_std`, no dependencies, wasm-safe.
  It has the encoder and decoder plus `#[derive(Wire)]` for structs and enums. The engine SDK's
  typed `pub_fn` uses it, so no Rust author packs bytes by hand.

### 3. Ids, signatures and effects: core rules, host scheme

- **The core specifies** the hash (FNV-1a 64) and the type-spelling grammar a signature is
  hashed from (`offers::spell`'s rules, published). Any producer computes the same signature.
- **The id scheme** (`<mod>::<Component>.<fn>`, trait method ids, component type ids) and
  `FunctionAccess` are Manifold's call ABI. They are specified in patina-manifold
  (`docs/call-abi.md`), since another host's mod calls would have their own scheme.
- **Effects:** a Patina function's reads and writes stay compiler-derived. A Rust function's
  come from `@reads`/`@changes` in its generated interface, which the SDK derives where it can
  (from the typed context's accessors), else the author writes them. A function with neither
  is treated as touching everything: always correct, just never parallel.

### 4. What a non-Patina `pub` surface may contain, version 1

| Allowed in v1 | Not yet | Why not yet |
|---|---|---|
| int, float, bool, text, quantities | conserved amounts, unique values (A6, O7) | Their guarantees need the Patina run's ledger; a Rust side can't keep them |
| structs, enums with payloads, lists, maps, `T?` | functions that `wait` | Rust-side suspension through the SDK isn't designed yet |
| the host's value types (entity, block position…) | offering a Patina trait | Trait shapes need the published shape hash first |
| `fails E` (from `Result<T, E>`), events it emits, data keys | | |

The checker refuses the rest at the producer's interface with a clear code. Later versions widen
this list, each with its spec row.

*Stage 23 widened it:* functions that wait, conserved amounts, the host's unique values
and units that offer traits are read from any producer, as from Patina. *Stage 39
widened it to the rest:* a unique struct, a struct that offers a trait, a trait's
defaults and events. Only code (P0239) is refused. See the entries below, and
[Interfaces](../reference/interfaces.md#what-another-toolchain-may-write).

### 5. Shared types: Patina contract mods, with generated Rust bindings

A type shared by several mods lives in a `kind = "contract"` mod written in Patina (X2). It is
the canonical source for every language, and `cargo mod` generates Rust types and call stubs
from its interface. A Rust mod's own `pub` structs (the ones it returns) go in its generated
interface, with no contract needed. Defining shared types in Rust would make Rust the
source of truth for Patina mods, the opposite of the owner's rule that Patina is the main
language.

## Answers to the handoff's four questions

1. **No.** A dependency without an interface is silently empty, and every name used from it
   fails as an unknown name. This proposal makes it an explicit error that says why.
2. **Split by layer.** The interface format, grading, the value encoding and the hash are in the
   core, so the core publishes those specs. The id scheme, `FunctionAccess` and the call glue are
   Manifold's call ABI, so patina-manifold publishes that one. Manifold's value types become
   host data in its profile.
3. **Not stable enough to freeze yet.** It has heavy churn, comment marks, Manifold bridges, and
   no wire version. Stage A below freezes it as version 2 and pins it with goldens. Part 1
   (typed Rust functions) can start as soon as `patina-wire 1` is written, since it needs only
   the encoding. Part 3 (`cargo mod` interface and bindings) waits for stage A.
4. **Agreed,** with one addition: contract mods in Patina for shared types, generated Rust
   bindings, and a Rust mod's own returned types declared in its generated interface.

## Stages (on the experimental branches)

- **A: core and patina-manifold.**
  - interface format v2 (marks as syntax, producer and edition header, old-mark reader for v1);
  - the no-interface error;
  - `value-encoding.md` with goldens;
  - the `patina-wire` crate;
  - host value types as profile data;
  - patina-manifold's `call-abi.md`;
  - an interface checker (`patina interface check <file>`) other toolchains run in their tests.

  Proof: the oracle zero-diff on code, and the 261 Manifold sources build the same modules.
  Their interface sections change only by the header and mark spelling, which is listed.
- **B: the engine's experimental branch,** a worktree off `next`:
  - typed `#[pub_fn]` on `patina-wire`: encoding, signature from the spelling rules, `Result`
    to `fails`, access where derivable;
  - `call-provider` rewritten on it;
  - a Patina test mod calling it.
- **C: the engine's `cargo mod`:**
  - write the v2 interface for a Rust mod;
  - generate Rust bindings from a Patina or contract interface;
  - write `manifold.debug` line tables.

  Proof: an e2e where Patina calls Rust, Rust calls Patina, both share a contract type, and a
  breaking change to the Rust mod is graded as one.

## For the owner

One foundational choice: **the interface stays Patina declaration text (the `.d.ts` model)**
rather than a neutral schema such as WIT or JSON. Recommended for the reasons in design 1. The
rest follows from decisions already made: Patina is the main language, X2, X6, and no engine
feature reachable from only one language.

## Stage log

### A1: the value encoding (core and patina-manifold, 2026-12-07)

Design 2 and 3. `patina-wire` (`crates/patina-wire`, `no_std` + `alloc`, no
dependencies, wasm32-safe) and `patina-wire-derive` (`#[derive(Wire, Spell)]`); the specs
`value-encoding.md` (`patina-wire 1`, a worked example per row, the niche rule, `fails`,
host-run handles, host value types) and `signatures.md` (FNV-1a 64, the spelling grammar,
five pinned hashes). The compiler's wire is built from the crate's primitives, and
`tests/wire_agrees.rs` runs 19 types' generated encoders and decoders against the crate on
random values both ways. Host value types became profile data (a flat layout's `"wire"`
list); Manifold's point, block position and stack moved out of the core into its
`surface.json`. Signature spelling moved into the core (`patina_link::wire::spell`).
Oracle: no difference in 261 cases. Detail: the agnostic-core proposal's "Interop A1".

### Stage 15, part 2: interface format v2 (core and patina-manifold, 2026-12-07)

Design 1 and 4. Marks are syntax (`@computes_only`, `@waits`, `@key(ns:name)`,
`@reads(…)`/`@changes(…)`, and a host's own from its profile's `marks`); a mark written in
a mod's own script is P0234. The header is `patina-interface 2 producer=<tool>/<version>
edition=<e> ns=<namespace>` (P0239 for a bad one). A dependency with no interface is P0233
at each use. Another toolchain's interface may not declare conserved or unique values
(P0235), functions that wait (P0236) or offered traits (P0237), nor hold code (P0239); an
unknown mark is P0238 from any producer. `patina interface check <file>` runs the checks a
dependent runs, for another toolchain's tests. The `// bridge(stage 4)` stubs went with
the old format. The oracle's only change was the hash a component keeps of a dependency's
interface text, now read with `@` marks; the code built was byte-identical. Detail: the
agnostic-core proposal's "Stage 15".

### B: typed `#[pub_fn]` (engine `exp/agnostic-interop`, 2026-12-07)

A Rust mod offers typed functions with `#[pub_fn]` and calls them with `Remote<A, R, E>`.
Values travel in `patina-wire 1`; `Result<T, E>` is `fails E`; ids follow Patina's scheme
(`<mod>::<Unit>.<fn>`, a free function `<mod>::<fn>`); the signature hash is computed from
the types' `Spell`, the same text and hash Patina's compiler makes; access comes from
`reads(..)`/`changes(..)`, `computes_only`, the `On<C>` context, or else everything.
`call-provider` was rewritten on it, and a Patina mod calls it. The raw macro became
`pub_fn_bytes!`.

### C: `cargo mod` interfaces and bindings (engine `exp/agnostic-interop`, 2026-12-07)

`cargo mod build` writes a Rust mod's interface as version 2 text
(`producer=cargo-mod/<version>`) into its component's `patina:interface` section, from the
records `#[pub_fn]` keeps beside each registration; free functions and `pub_fn_bytes!`
functions are left out, each named. `cargo mod bindings` reads the interfaces of the
dependencies a mod lists and writes checked-in Rust bindings: types deriving `Wire` and
`Spell`, and per unit its type id and a typed `Remote` per `pub fn`; what Rust can't call
yet (traits, conserved or unique types, waiting functions, host types) is left out, named.
Patina's grader grades the written text in cargo-mod's tests. The end-to-end proof,
`mod_calls_patina_e2e.rs`: a Patina mod calls a Rust mod through the interface the build
wrote, and a Rust mod with only generated bindings calls a Patina mod with a struct from a
contract written in Patina that both depend on.

### Stage 17: version 2 only (core, 2026-12-07)

The owner's rule before launch (backward compatibility keeps nothing) removed the
version 1 reader that design 1 kept for one format version (`marks::upgrade_v1`, the
header's version 1 branch): a version 1 section is P0239. Dependencies a build has the
source of are built from it, and patina-manifold's tests build the base packs' surfaces
from their scripts rather than read their committed release interfaces.

### Stage 23: the interop leftovers (core, engine `exp/agnostic-interop`, 2026-12-08)

Built:

- **Another toolchain's interface (core).** These are read as Patina's:
  - functions marked `@waits` (P0236 is retired). A host whose calls between mods can't
    pause refuses the dependent's call (P0980), whoever built the callee;
  - conserved kinds and amounts, and the host's unique values. The host's ledger keeps
    them, so a handle crosses;
  - units that offer a trait. They are checked as a Patina offer is (P0425 to P0428), and
    must declare every function the trait promises, a default's too (P0237).

  Still refused: a unique struct (P0235), a struct that offers a trait (P0237) and code
  (P0239).
- **Trait shapes (core).** The shape text is published (`patina_wire::signature::
  TraitShape`, [Signatures](../reference/signatures.md#trait-shapes)), and the generic
  host's find id uses it. An event without values is spelled `event x;` on every host.
- **Engine.**
  - A `#[pub_fn]` returning `Answer<R>` waits (`@waits`), and its task finishes it typed.
  - `#[pub_event]` declares a component's event, which goes into the interface.
  - `cargo mod bindings` writes the host's value types as Rust (`src/bindings/host.rs`),
    from Manifold's prelude by role.
  - `cargo mod publish` grades a Rust release (its interface section and public data
    keys) against `.patina/interface.pta`.
  - The engine's `docs/architecture/call-abi.md` is the ABI as built.

Data keys don't go in the interface section: a dependent's checker reads them from the
dependency's own folder, whoever built it. They are in the release record, where grading
reads them.

### Stage 34: amounts, traits, hearing and line tables from Rust (engine `exp/agnostic-interop`, 2026-12-09)

Built in the engine, with no change to what the core reads. The engine's
`docs/superpowers/specs/2026-12-07-typed-mod-calls.md` has the design.

- **Conserved amounts.** `Amount<K>` is a held amount whose kind `K` carries the kind's
  key, so it spells `amount <key>`. `#[pub_amount]` declares a kind of the mod's own; the
  interface says `pub amount Coin` and the build writes the kind's data file.
- **Traits.** `#[pub_trait]` declares one, and `#[pub_fn(offers = Trait)]` offers its
  functions. The interface records are version 3 (amounts, trait shapes, offers), so the
  writer says `pub trait Weighs { … }` and `pub component Purse: Weighs`, after checking
  the offer as a Patina offer is checked. Bindings turn a bound mod's trait into a type
  with a `Remote` per function and its shape, found with `OfferingOf::trait_of`.
- **Hearing events.** A bound mod's `pub event` becomes a struct a handler names in
  `hears!`, which makes the handler declarations a Patina `on dep.event` handler makes;
  `Heard::of` reads a record.
- **Line tables.** `cargo mod build` writes a Rust mod's `manifold.debug` from its DWARF
  line program, through the core's `patina_wasm::debug::Writer` (core `d1f7d191`), so a
  Rust trap names its line. Library code inlined into the mod's own takes the line of the
  mod's call.

The proof is a served session where a Rust mod and a Patina mod find and call each
other's traits, pass each other's amounts, and hear each other's events.

### Stage 39: defaults, trait events, trait values, unique structs and stacks, both ways (core, Manifold, engine `exp/agnostic-interop`, 2026-12-09)

- **Defaults run in the trait's mod** (the owner's decision). An offerer leaves a
  defaulted function out; a call of it goes to the declaring mod, which runs the body
  with the offerer as its receiver. Interface version 3 marks the function `@default`,
  for every producer. `#[pub_trait]` takes `&self` default bodies.
- **Trait events.** `#[pub_trait(events(…))]` and `#[trait_event(Trait)]` declare
  them; a Rust offerer raises one with `raise_on`, and bindings give each a
  `TraitEvent` struct a Rust handler hears; a Patina mod hears one with
  `on Trait.event(thing, …)`.
- **Structs offering a trait.** `#[pub_struct(offers = Trait)]`; the value crosses as
  `TraitValue<T>`, keyed by its mod, and a call through the trait on it runs there.
- **Unique structs and item stacks.** `#[pub_struct(unique)]` and the host's
  `ItemStack` cross with their ownership (`Unique<T>`, which can't be copied and fails
  the run if dropped). A call that did nothing hands its arguments back
  (`call_keeping`), and a plain `call` drops them, which fails the run.

The engine's `docs/architecture/rust-and-patina.md` is the guide.

### Deferred

- **A free function callable from Patina:** out by the owner's decision (stage 39's
  brief). An interface declares functions of units, and of structs through traits.
- **`patina-wire` from crates.io:** the owner's to publish.
- **A quantity or `text` in a Rust binding:** the SDK has no Rust types for `time`,
  `distance` and the other quantities, or for `text`, and choosing them (newtypes or a
  units crate, and how they convert) is an SDK design of its own; the bindings leave
  such a function out and say why. The SDK's unit types come first.
- **No version field on the wire:** version 1 is all any compiler writes, and a later
  version must say how a reader tells them apart.
