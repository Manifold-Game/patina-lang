# Fuzzing and differential testing

`crates/patina-fuzz` holds properties of the compiler that no example can show,
checked on generated inputs (verification plan, item 4). Both run in the normal test
runner on stable Rust, on every platform: no `cargo fuzz`, no nightly.

## What is checked

- **Never crash** (`tests/never_crash.rs`). The lexer, the tree parser
  and the expression parser; the formatter; the checker and lowering
  (`patina_interp::front`); a whole build against the toy host's bundle and the net
  host's (the database's every stage, the generic backend, the wasm and the link);
  and the language server's requests, on both hosts (hover, definition, completion, signature help, rename,
  code actions, formatting, edits) over an in-memory mod. None may panic (a panic the
  code catches itself, as the language server does, counts too), run past a deadline,
  or overflow the compiler's stack (`COMPILER_STACK`). Some stages also keep a
  property: the lexer's tokens and the parser's tree are the file's text, byte for
  byte, and the formatter never refuses a file that parses and gives a file that is
  formatted already.
- **What a build reads beside scripts** (`tests/never_crash.rs`). Interface text
  (`src/iface.rs`: the interfaces of the toy's programs of several mods and the
  examples of `docs/reference/interfaces.md`, their `patina-interface 2` header changed
  — another producer or toolchain, another version, a key dropped, doubled or unknown,
  another namespace — or their declarations mutated) goes through `patina interface
  check` on both hosts and through a dependent's reader, and a dependent builds
  against what it reads. A host's `host.json` (`src/profile.rs`) with one to three of
  its `surface` and `guest` nodes dropped, renamed, doubled, replaced by another kind
  of value or by a value from elsewhere, or its text cut short, loads or is refused
  with an error; when it loads, a script of the host's corpus builds against it.
- **`patina-wire`** (`tests/wire.rs`). Its reader's primitives in any order, and its
  `Wire` decoders for the encoding's Rust rows and the `#[derive(Wire)]` shapes its own
  tests define (generics, renames, tuple, unit and empty forms, enums with and without
  values), never panic or hang on any bytes; what reads writes bytes that read back
  the same; values read back as they were written, bit for bit.
- **Differential** (`tests/differential.rs`). Generated well-typed programs
  (`src/programs.rs`: ints, floats, bools, time, distance and speed; lists, maps,
  optionals, a struct, an enum; `if`, `match`, every loop, `break`, `continue`,
  closures, the maths functions, functions of the actor and functions that
  `fail`, handled with `??`, `match` and `try`, their work undone) run five ways: the
  PIR interpreter on the optimised PIR and on the PIR with the optimiser off, the
  wasm the backend makes from each in `wasmi`, an interpreter that shares no code
  with the others, and the component the toy host's generic backend builds, run on
  wasmtime as the toy runs it, its answers read back from the state it keeps (a var's
  bytes, so a float keeps every bit). Every answer must be the same bits on all five
  (any NaN with any NaN), and the same as an oracle that evaluates the program in Rust as the language
  reference says, with `libm` (deterministic maths, as a host runs it) for `sin`, `exp`,
  `pow` and the rest. A run that fails (an overflow, a zero divisor, a write outside a
  list) must fail on every path, with the same words on the compiled ones.
- **Several mods** (`tests/several_mods.rs`). Generated projects of two to four mods
  on the toy host (`src/multi.rs`): calls into dependencies, some of which fail and
  are handled, so the callee's work is undone with the caller's; a trait one mod
  declares, offered by others' actors and asked with `world.all`; `if mod` on an
  optional dependency, loaded or not; events heard by their own actor and by other
  mods, and private events nothing hears; ticks. The toy's three runners (the
  interpreter, the core module on wasmi, the component on wasmtime) must give one
  transcript, every mod's state included, and it must be what a model in Rust
  (`src/multi/model.rs`) says.
- **The ledger** (`tests/ledger.rs`). Generated programs that move a conserved amount
  (`src/ledger.rs`): mint, merge, split, burn, hand over to another mod and take back,
  a dependency's call that mints and then may fail, a mod's own moves that fail half
  way, a split of more than a held value holds (a fault), a run that ends holding
  coins (refused). After every run, on all three runners, every cell of the ledger is
  at least zero and their total is what was minted less what was burned (counted by
  vars that are undone with the ledger), and a run that faults changes no cell.
- **Many nodes** (`tests/net_nodes.rs`). Generated programs on the net host
  (`src/net.rs`): parts on two to four nodes that call each other's functions across
  nodes (failing and undone, or coming back to a node whose run is in progress,
  which the host refuses), start calls that wait and then call a waiting function on
  another node or wait for another node's event, raise events from `on beat`, and are
  reloaded between beats. About a third of the programs of several parts write each
  part as a mod of its own, using the mods of the parts after it, so calls cross mods
  as well as nodes. Its three runners must give one transcript.
- **The maths** (`tests/maths.rs`). Each maths function, compiled from Patina, gives
  `libm`'s exact bits in the interpreter and as wasm on random inputs of every kind
  (huge, tiny, subnormal, next to multiples of π/2, infinite, NaN), and
  `a_huge_angle_still_has_a_sine` holds `sin`, `cos` and `tan` to libm's bits past
  2^20·π/2, where libm reduces with `rem_pio2_large`: every exponent up to the largest
  double, and next to multiples of π/2 far out. Each call has its own fuel, so a long
  run (`PATINA_FUZZ_CASES`) is as strict as a short one.

Inputs for the never-crash tests are random text, token soup made of the corpus's
own words, and mutations of the real corpus (`conformance/core` and the toy host's
scripts, `corpus::core()`): tokens and lines deleted, duplicated, swapped or replaced,
characters dropped in, the file cut short, pieces of other files spliced in, and
nesting and chains around the language's depth limit (`MAX_NESTING`). The corpus
also holds seeds (`corpus::SEEDS`): shapes the real files lack in which a failure was
found, so mutations start from them too.

The generated programs of several mods, of the ledger and of many nodes are made by
small generators of statements, each a function of the place it writes in (what that
place may call, raise or wait for), and shrunk by dropping statements, ticks, beats
and nodes while they still fail the same way (`campaign::programs`).

## Running it

The default run is bounded and seeded, the same cases every time; it is part of the
crate's tests and takes about a minute:

```
cargo nextest run -p patina-fuzz
```

A host runs the same campaigns over its own corpus and backend: `campaign::fuzz` takes
the corpus (`Corpus::read`) and the stage. Manifold's, over its examples, conformance
folders, test mods and reference, with a whole build against the engine's host bundle,
is `crates/fuzz` in the patina-manifold repository.

A long run sets how many cases each test runs, and where the seeds start (a new seed
is new cases); it prints its progress:

```
PATINA_FUZZ_CASES=200000 PATINA_FUZZ_SEED=1 cargo nextest run -p patina-fuzz \
    --no-capture --test-threads 5
```

Lease it like any long build (`desk-lease --small --est 60m …`). One test alone:
`… -E 'test(generated_programs_agree_every_way)'`. A release build
(`--cargo-profile release`) runs the cases several times faster.

## When it finds something

A test stops after a dozen (a program campaign: eight) distinct failures and reports each once, minimised: the
never-crash tests delete lines, then tokens, then characters while the input still
fails at the same place; the differential test drops statements while the program still
disagrees the same way. The report prints the input as a Rust string, ready to paste
into `tests/regressions.rs`, where every bug found so far stays as a plain test.

A stack overflow ends the process before anything can be reported: the input that did
it is in `target/fuzz/last-<test>.pta`, written before each case.

## Findings

What the campaigns found, and how each was settled; each keeps its reproducer as a
plain test:

- **A list of items that take no bytes read its whole length** (fixed, stage 32).
  `Vec<()>` (or a list of an empty struct) read from a length of 2^64 − 1 and nothing
  after read that many items one by one, which never ended. The specification now says
  a list's item takes a byte or more, so a reader refuses a length longer than the bytes
  left (`Reader::length`, `End`), and Patina hands no list of a struct with no fields to
  another mod (P0215). `tests/wire.rs` reads `Vec<()>` and `Vec<Empty>` with the rest,
  and `a_list_of_nothing_reads_no_further_than_its_bytes` keeps the reproducer:
  `patina_wire::from_bytes::<Vec<()>>(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
  0xff, 0xff, 0x01])`.
- **`Coins.zero` outside a var's start said "there is nothing called `Coins` here"
  (P0203)**, where the reference names P0701 (`docs/reference/unique.md`): `return
  Coins.zero` in a function of a mod that declares `pub stock Coins`. Fixed by D34
  (`cea4799c`): it is P0701, with what to write instead. The toy's mistakes
  `zero_in_code` and `zero_returned` keep both forms. `Coins.zero` stays an error in
  code, so the ledger's generator still writes `Coins.mint(0, reason: "none")` for an
  empty amount.
