# Fuzzing and differential testing

`crates/patina-fuzz` holds two properties of the compiler that no example can show,
checked on generated inputs (verification plan, item 4). Both run in the normal test
runner on stable Rust, on every platform: no `cargo fuzz`, no nightly.

## What is checked

- **Never crash** (`tests/never_crash.rs`). The lexer, the tree parser
  and the expression parser; the formatter; the checker and lowering
  (`patina_interp::front`); a whole build against the toy host's bundle (the
  database's every stage, the generic backend, the wasm and the link); and the
  language server's requests (hover, definition, completion, signature help, rename,
  code actions, formatting, edits) over an in-memory mod. None may panic (a panic the
  code catches itself, as the language server does, counts too), run past a deadline,
  or overflow the compiler's stack (`COMPILER_STACK`). Some stages also keep a
  property: the lexer's tokens and the parser's tree are the file's text, byte for
  byte, and the formatter never refuses a file that parses and gives a file that is
  formatted already.
- **Differential** (`tests/differential.rs`). Generated well-typed programs
  (`src/programs.rs`: ints, floats, bools, time, distance and speed; lists, maps,
  optionals, a struct, an enum; `if`, `match`, every loop, `break`, `continue`,
  closures, the maths functions, functions of the actor and functions that
  `fail`, handled with `??`, `match` and `try`, their work undone) run four ways: the
  PIR interpreter on the optimised PIR and on the PIR with the optimiser off, and the
  wasm the backend makes from each in `wasmi`, an interpreter that shares no code
  with the others. Every answer must be the same bits on all four (any NaN with any
  NaN), and the same as an oracle that evaluates the program in Rust as the language
  reference says, with `libm` (deterministic maths, as a host runs it) for `sin`, `exp`,
  `pow` and the rest. A run that fails (an overflow, a zero divisor, a write outside a
  list) must fail on every path, with the same words on the compiled ones.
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
nesting and chains around the language's depth limit (`MAX_NESTING`).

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

A test stops after a dozen distinct failures and reports each once, minimised: the
never-crash tests delete lines, then tokens, then characters while the input still
fails at the same place; the differential test drops statements while the program still
disagrees the same way. The report prints the input as a Rust string, ready to paste
into `tests/regressions.rs`, where every bug found so far stays as a plain test.

A stack overflow ends the process before anything can be reported: the input that did
it is in `target/fuzz/last-<test>.pta`, written before each case.
