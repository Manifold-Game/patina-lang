# Compiler architecture

How the Patina compiler is built: its crates, its stages, the data that flows between
them, and the reasons for each choice. This is the design of the finished compiler, not
of a prototype. The first slice (a click counter, end to end) builds every stage in this
shape, each handling a small part of the language, and later work widens the stages
rather than replacing them.

The language itself is in [decisions](decisions.md) and [the grammar](grammar.md); the
host surface is in [the host API page](host-api.md); the speed and iteration targets are
in [performance goals](performance-goals.md).

## What the compiler must do

- **Turn a save into running code in about a second.** The budget, from the guest-runtime
  engine spec: under 200 ms from a saved file to the swap for a small module, most of it
  the engine's. The compiler's share is tens of milliseconds for an edit inside one
  function. Every stage is incremental for that reason, not for build farms.
- **Never break a running game.** A save that does not compile changes nothing: the world
  keeps the last code that compiled, and the errors point at the source.
- **Run anywhere the studio runs.** The compiler itself builds for
  `wasm32-unknown-unknown`, so the browser studio compiles locally. No stage may need a
  native toolchain, a subprocess, a file system or threads.
- **Serve a language server from the same code.** Hovers, completions, diagnostics as
  you type and quick fixes come from the same front end the build uses, over the same
  database, so the editor and the build never disagree.
- **Know nothing about one engine.** The compiler reads a host description. Manifold is
  the first host; everything Manifold-specific sits in one backend crate.
- **Keep the engine's guarantees.** Determinism (P7), the effect classes (H3), runs and
  undo (A2), and the engine's scratch-memory contract (guest-runtime §1.4) are the
  compiler's rules too.

## The pipeline

```text
 .pta source ──► lex ──► parse ──► CST (lossless) ──► AST view
                                                       │
       host bundle ─────────────────────────┐          ▼
  (host.json, WIT, payload schemas,         │   item tree (per file) ──► def map (per mod)
   signature list)                          │          │                     │
                                            ▼          ▼                     ▼
                                     host model ──► resolve ──► type check (per body)
                                                                     │
                                                                     ▼
                                                           typed bodies (THIR)
                                                                     │  lower
                                                                     ▼
                                                     PIR (per function, structured)
                                                                     │  passes: runs, suspend (later)
                                                                     ▼
                                       host backend (Manifold): entry points, glue, declarations
                                                                     │
                                                                     ▼
                                     wasm backend: core module (wasm-encoder) + name + manifold.debug
                                                                     │  wit-component
                                                                     ▼
                                        component + contract summary + persist rows ──► mod folder
                                                                     │
                                                       engine code watch: reload, migrate state
```

Each arrow is a query in the database (below), keyed so that an edit recomputes only what
it touched.

## Crate layout

| Crate | Role | Depends on |
|---|---|---|
| `patina-syntax` | Lexer, lossless syntax tree, error-tolerant parser, typed AST views, the formatter (`format`) | nothing |
| `patina-host` | The host model: reads the host bundle into typed tables (kinds, members, events, effects, sides, call modes, payload schemas, WIT packages, signatures); schema-driven postcard values | `serde_json`, `wit-parser` |
| `patina-sema` | Item trees, name resolution, the type checker, effect inference, diagnostics with quick fixes; produces typed bodies | syntax, host |
| `patina-ir` | PIR: the mid-level IR, lowering from typed bodies, its verifier and passes (runs, later suspension and the optimiser) | sema |
| `patina-wasm` | PIR to a core module: instruction selection, the runtime library, the canonical ABI, the name section and `manifold.debug`; component encoding | ir, `wasm-encoder`, `wit-component` |
| `patina-manifold` | The Manifold host backend: event and handler wiring, component parts, declarations, the package (component, `contract.toml`, persist rows), screen-binding checks | host, ir, wasm |
| `patina-db` | The incremental database every tool queries | all of the above |
| `patina` (CLI) | `patina build`, `patina check`, `patina watch`, `patina fmt`, `patina lsp` (the server over the folders on disk) | db, lsp |
| `patina-lsp` | The language server's protocol and features, reading mods through a `Mods` trait the command line implements with its sessions (and a browser studio can implement over its own files) | db |
| `patina-corpus` | The conformance ladder over `examples/` | syntax, db |

Why this split:

- **Stages are crates because their dependencies differ.** The syntax crate has none, so
  the formatter and the studio's highlighter take it alone. The wasm backend is the only
  crate that knows WebAssembly, and the Manifold backend the only one that knows Manifold.
  A second host is a second backend crate beside `patina-manifold`.
- **The host model is separate from the checker** because the corpus tools, the studio's
  API browser and the backend read it too, and because it is the one place that knows
  the host bundle's file formats.
- **Fewer, larger crates were considered** (one `patina-compiler` crate). It builds faster
  from scratch, but every change then rebuilds the whole compiler, the boundaries erode,
  and the wasm-only dependencies leak into the language server's build. The split costs
  some `pub` surface; it is worth it.

The existing `patina-syntax` recogniser (written to check the grammar against the corpus)
stays until the tree-building parser accepts the whole corpus; the corpus runner then
switches over and the recogniser is deleted. Until then the gap report keeps measuring
the grammar.

## Front end

### Syntax: a lossless tree

The parser builds a **lossless concrete syntax tree**: every byte of the file is in it,
comments and whitespace as trivia tokens beside the tokens they surround. Typed AST views
(`Component`, `Handler`, `BinaryExpr`…) are thin wrappers over tree nodes that find their
children by kind.

- **Why lossless.** The formatter, quick fixes (which edit text), rename, hover ranges and
  the "end-of-line comment is a setting's tooltip" rule (E6) all need the exact source.
  Rebuilding text from an abstract tree loses comments.
- **Error tolerant.** The parser never stops at the first error: it records the error,
  wraps what it could not parse in an `Error` node and resynchronises at the next line or
  closing brace. A half-typed handler still yields an item tree, so the rest of the mod
  still checks and the language server still answers.
- **Newlines are tokens.** Patina ends statements at newlines (grammar: lexical
  structure). The lexer keeps every newline as trivia; the parser decides where one ends
  a statement, using the same continuation rules the draft lexer implements. Keeping the
  decision in the parser, not the lexer, is what makes the tree lossless.
- **Code in text is in the tree.** A text literal with `{…}` in it, where a value
  stands, is a `Text` node: its text as written (`TextPiece` tokens) and an `Interp` node
  for each `{…}`, whose code the parser reads where it stands, counting nesting on from
  the text (FL C33). Hover, definition and completion inside text read the tree as they
  do anywhere else; the checker types each `{…}` from it. Text with no `{…}` is one `Str`
  token, and the formatter prints any literal as written.
- **Whole-file reparse.** Patina files are small, so a save reparses the file (well
  under a millisecond). Incremental reparsing of edited ranges (red-green trees, as
  rust-analyzer does) was weighed: it saves microseconds on files this size and costs a
  more complex tree. Trees are immutable values, so the choice can be revisited without
  touching other stages.

### The database: queries with early cutoff

Every stage is a **query**: a pure function of its inputs, memoised, recomputed only when
an input changes, and allowed to stop the recomputation early when its answer comes out
the same as before ("early cutoff"). The inputs are the files' text and the host bundle.

| Query | Key | Recomputed when |
|---|---|---|
| `parse(file)` | the file's text | its text changes |
| `items(file)` | path, text, the mod's amount types, the types every file sees | any of those change |
| `check(body)` | the body's text, its place in the mod, and everything the mod declares, positions aside | the body changes, or any declaration in the mod changes |
| `lower(body)` | the checked body, its first line, the text its lines are counted in, its component's frame, the mod's names | any of those change |
| link, encode | not cached | every build |

The database does not record which signatures a body looked up. It hashes everything the
mod declares into one value, so an edit inside a body rechecks that body alone, and an
edit to any declaration rechecks every body. That is coarser than per-body dependencies
and cheap at the size of a mod. What it must never do is leave something out of a key: so
the hash is built from full patterns over the signature types (a field added to one stops
`patina-db` compiling until it is hashed or marked a position), a cached check that kept
a position outside its own body is reused only while no declaration moved, lowering is
handed a line table made from its key, and a verify mode (`Db::set_verify(true)`, or
`PATINA_VERIFY_REUSE=1`) recomputes every reused result and reports a difference as
`P0991`. Keys are 128-bit hashes; results unused for eight builds are dropped. Only the
shape ledger persists between runs. (Rewritten after the foundation review, 2026-11-13:
the first table described finer queries than the code had, and reuse keys that left
fields out gave stale results.)

**One database, two users.** `patina watch` (and the studio's save) and the language
server hold the same database. The language server asks `check_body` for the open
function on every keystroke and gets diagnostics without building; the build asks
`package` on save and reuses everything the editor already computed. *As built (the language server, milestone 1):* `patina lsp` holds a driver session
per mod, read through a disk that lays the editor's open buffers over the files. Every
edit runs the front end (`Db::check`: the build stopped before lowering, keeping the
trees, declarations and typed bodies for hover and definition), and once no newer edit
waits, `patina check`'s whole build without writing, so the reload check's warnings show
on the edit (O5); an open or a save runs the whole build. The reload check of an
editor's build compares with the folder's component, never with the editor's own last
check. On the questbook an edit's first diagnostics take 1.5 ms and the whole build 10 ms
(`crates/patina/tests/lsp_costs.rs`). *Milestone 2:* completion and signature help read
the receiver's type from a second front-end check of the edited file with the receiver's
text bound to a local above the statement being typed (code being typed rarely parses;
4.2 ms on the questbook); a definition outside the mod opens the host's prelude, written
read-only once, or the dependency's own files; data and screen files hover and go to the
scripts' declarations they name.

**Completion in data files** (Q2; criterion 5). A data file being typed rarely reads as
RON, and the checker's reader (`patina_sema::data::read`) rightly refuses it, so
completion doesn't parse the file. It reads only the text *before the cursor*, with a
tolerant scanner that keeps strings, comments and brackets apart and needs nothing to
close, into the path from the file's top to the cursor: each record still open, with the
struct it names (`Collect(`) or none, the fields it has written, and the label being
filled (`count:`); each list still open. That path is walked from the kind's root struct,
as hover walks a whole file, to what the cursor stands in:

- in a record, where a field's name goes (after `(` or `,`): the struct's fields not
  written yet, each with its type;
- where a value goes (after `label:`, in a list, at the top): by the type wanted. A
  struct: its name, to open with `(`; a trait: the structs of the mod and its dependencies
  that offer it, as the checker accepts; an enum: its cases; an asset: the catalog's keys
  of its kind (inside the string's quotes too); a `bool`: `true` and `false`; an optional:
  what its value takes, and `None` and `Some`.

It costs one scan of the text before the cursor and the analysis the server already holds
(the kinds, the structs, the catalog): no check or build runs. It stays within the
language server. Screens (`.ui.ron`) are a grammar of their own, and are not completed.

**Salsa or our own.** Salsa (rust-analyzer's and ty's query engine, which runs in the
browser in ty's playground) was weighed against a small database of our own. The design
is salsa-shaped either way: inputs, memoised queries, early cutoff by value equality, ids
that survive edits. We start with our own, about a few hundred lines, because:

- Patina's dependency structure is shallow by design: one namespace per mod (X1),
  explicit cross-mod interfaces (X6), no macros, so "which bodies does a signature change
  affect" is answered today by rechecking every body when any signature changes;
  recording per body the signatures it looked up is the next step if a mod grows large
  enough to need it;
- the compiler must run in a browser worker without threads, and our own tables have no
  synchronisation at all;
- salsa is pre-1.0 and its API has changed several times; the compiler's core should not
  move with it.

The cost is that cancellation (dropping a stale language-server request when the user
types again) is ours to write. If the language server needs more than recording plus
early cutoff, moving to salsa is mechanical, because the query boundaries are the same.

**Stable ids.** Items are named by path within the mod (`Counter`, `Counter.on_use`),
not by position, so inserting a function above another changes neither's id. The same
ids give the engine its stable function numbers (calls, wait sites, upgrade functions:
host-api, "Calls between mods"), so a reload that edits one body keeps every other
function's identity.

### Resolution and checking

- **Item trees, then the def map.** Each file's item tree lists its items; the def map
  merges a mod's files, its dependencies' published interfaces (X1, X6) and the host's
  built-in kinds into one namespace, with the X1 shadowing and clash rules.
- **Names in bodies** resolve against, innermost first: locals, parameters, the
  component's members (used bare, C7), the mod's items, then the host. A local or
  parameter that reuses a member's name is an error (C7).
- **Types** are inferred from starting values and enforced (decisions, "Types and
  values"). Inference is local and bidirectional: a body's expressions are typed from
  the bottom up, with the expected type pushed down where it is known (a literal string
  becomes `text` where `text` is expected, C11; a bare `0` takes the unit the context
  wants, D18; `.countdown` needs a known enum, M5). There is no whole-program inference:
  signatures are written or fixed by their starting value, which keeps checking per body
  and the errors local.
- **Effects** (computes only, waits, fails, predicted-safe, sides) are inferred per
  function from the host's effect classes and the functions it calls, and checked where a
  rule needs them (H3, P3, A1). They come from `host.json`, never from a hand list.
- **Typed bodies (THIR)** are the checker's output: every expression carries its type,
  every name its resolved definition, every call its target (a Patina function, a host
  binding or an intrinsic). Lowering reads only this.

## The IR: PIR

PIR sits between typed bodies and WebAssembly. It is where the language's runtime
meaning is decided once, so the wasm backend only selects instructions.

- **Structured, typed, virtual registers.** A function is a tree of blocks (`Block`,
  `If`, `Loop`, `Break`, `Return`) over typed local slots, with three-address
  instructions inside. Types are the machine's (`i32`, `i64`, `f64`) plus the language's
  value shapes (`Str`, `Text`, `Entity`, `Player`, records), which the backend lays out.
- **Why structured, not an SSA graph.** WebAssembly is structured, so a structured IR
  needs no relooper and maps one to one. Cranelift (and Winch for the fast tier, see
  performance goals) already does register allocation and the low-level optimisation, so
  the compiler's own optimiser only needs what Cranelift cannot see: inlining of small
  Patina functions, unboxing, and removing redundant state loads. Those run fine on a
  structured IR. SSA would help a heavy optimiser we do not plan to write.
- **The language's runtime meaning is explicit.** Component state is not a variable: PIR
  has `LoadState(part, field)` and `StoreState`, and a handler's state is materialised
  once per run and written back at its end. A run is explicit (`BeginRun`, `CommitRun`,
  `RollbackRun`) because A2's undo is the engine's journal. A host call is `CallHost`
  with a binding id, not raw WIT; the backend lowers it through the canonical ABI.
  Runtime faults are `Fault(kind, site)`, so every one has a position for the debug
  section.
- **Room for suspension.** `wait` will be `Suspend(site, live)`: an instruction that
  names its wait site and the locals live across it. A PIR pass turns a function with
  suspensions into a resumable state machine (see the spikes), before code generation,
  so the wasm backend never sees `wait`. *As built (fourth slice):* the state machine
  is made while a function that waits is lowered (`patina_ir::suspend` and
  `lower::lower_body`), not by a pass over finished PIR: liveness is computed on the
  typed body, whose locals have the names and types a site's layout hashes. The wasm
  backend still never sees `wait`.
- **Determinism is checked here.** Float operations are explicit PIR instructions; a
  pass rewrites the ones with no deterministic wasm instruction (transcendentals) to the
  engine's deterministic versions (P7), and nothing reads a clock except through a host
  binding.

## Code generation

### wasm-encoder, then wit-component

The wasm backend writes a **core module** with `wasm-encoder` and wraps it into a
**component** with `wit-component`, the same encoder `cargo mod build` uses (through
`wasm-tools component new`). Both are pure Rust, maintained by the Bytecode Alliance
with wasmtime, and build for wasm32.

Alternatives weighed:

| Route | Why not |
|---|---|
| Generate Rust and run rustc | No rustc in the browser; seconds to minutes per build, not milliseconds |
| Generate C or WAT and assemble | WAT is a text detour that costs parse time and loses nothing we need; C needs clang |
| Binaryen or LLVM as a library | C++, large, no in-browser build path that fits the studio, and an optimiser we mostly do not need |
| Write the component binary ourselves | The component format is still moving; `wit-component` tracks it and is what the engine's own tooling uses |

The backend owns the **canonical ABI** lowering for imports and exports: flattening, the
return area, `cabi_realloc`, string and list passing. It uses `wit-parser`'s own
`wasm_signature` and `SizeAlign`, so the layout of every WIT type comes from the
reference implementation, not from tables we keep.

### Memory and the runtime library

- **Scratch memory, always.** Patina modules declare `memory = "scratch"` (guest-runtime
  §1.4): linear memory holds nothing that must outlive a call. Component state lives in
  the engine; a call reads what it needs and writes back what it changed.
- **A bump allocator reset per call.** Every export call starts with an empty heap and
  allocates forward; the heap is dropped when the call returns. That is the cheapest
  allocator there is, needs no garbage collector, and suits the engine's model exactly:
  nothing survives a call except through the host. Long-lived values (lists in state,
  paused-call frames) are the host's. A call that allocates a lot (a big list built in a
  loop) is the risk; a size-classed free list inside the call is the planned remedy if
  measurements show it, and it changes nothing outside the runtime.
- **The runtime library is PIR built in Rust**, not a precompiled blob: the allocator,
  `cabi_realloc`, postcard varints, string building and the payload codecs are
  generated into each module, so there is one toolchain, one link step and no runtime
  version to keep in step with the compiler. As the language grows, the parts that can
  be Patina move to the standard library in Patina.

### Payload codecs from schemas

Many host calls take or return postcard payloads (`entity-events`, `host-events`,
`text-bytes`, `mod-declarations`). The engine publishes each payload's schema in its
contract (`contract.json`'s `payloads`). The compiler generates encoders and decoders from
those schemas: at compile time for constant payloads (the declarations, a fixed message),
and as PIR functions for runtime payloads (decoding an event batch, encoding a component
part). A new engine event therefore needs no compiler change, only a host-bundle update.

## The host

### The host bundle

The compiler reads four generated files from the engine, together called the host
bundle. The SDK ships them (`cargo mod host-description` prints the first):

| File | What the compiler takes from it |
|---|---|
| `host.json` | built-in kinds and their members, events (channel, bit, payload), asset namespaces, effect classes, sides, call modes, features, field kinds |
| `wit/` packages | the component types: what an import or export looks like, for `wit-component` and the canonical ABI |
| `contract.json` `payloads` | the postcard schema of every payload, with envelope versions |
| `signatures.txt` | each imported function's canonical signature hash, for the package's contract summary |

`patina-host` turns these into typed tables once per bundle (memoised in the database by
the bundle's content hash), so the checker asks "what is `Player.tell`" and gets a typed
answer.

### Bindings: Patina names to host functions

`host.json` describes the host in its own terms (`manifold:entity/messages#tell(to:
recipients, text: list<u8>, …)`); Patina's surface is `player.tell("Hi")`. A **binding**
connects them: the Patina signature, and how its arguments become the host call's
(`recipients::player(player.id)`, the text encoded as a `LocalizedText`, the style's key).

The end state is that bindings are Patina source, in a host prelude shipped with the
host bundle, written in a small foreign-function form that names WIT functions and
types directly. Rust's standard library over `libc` is the model. That keeps the compiler
generic: it knows WIT and the canonical ABI, and the host prelude knows the host.

**As built (second slice).** The surface is Patina source now: the host prelude
(`patina-manifold/prelude/manifold.pta`) declares the host's types, enums, events and
functions as `host` items, each naming its target by the host description's own names:

```text
host type Item: asset(item)
enum Axis { yaw, pitch, roll }
host event use(user: Entity) = "Entity.interacted"
host let Player.inventory: Inventory = "guest:inventory"
host fn Inventory.has(item: Item) -> bool = "Inventory.count"
host fn Entity.has_tag(tag: Tag) -> bool
```

The checker reads only the prelude (`patina_sema::prelude`): a `host type` says how its
values are carried (an asset key, an entity, an entity and a name), and a signature's id
is its place in the prelude. The backend resolves every target against the bundle when
it starts (a target the bundle lacks is a backend error naming it) and keeps, per target,
the argument mapping in Rust (`bindings::Lowering`), because the foreign-function form
still needs records, variants and lists. A target written `guest:…` is made in the guest
(a model's part is the entity and a name); a signature with no target checks, warns at
the call, and fails the run that reaches it, so a prelude can describe what a host will
have before it has it. The prelude ships with the backend for now; when the engine ships
it in the host bundle, it moves there unchanged.

### The Manifold backend

`patina-manifold` decides how Patina's constructs become a Manifold mod, as agreed in
the engine specs (host-api, "Compiling onto the host"):

- **Components become parts.** `<mod>:<component>` holds the server-only vars and always
  exists; each synced audience in use is a part `<mod>:<component>--<audience>`; the
  settings (`let`) are a settings-only part `<mod>:<component>--settings`, with each
  setting's metadata (its tooltip, the control its type picks, its unit), which the
  inspector and `/entity set` edit and code only reads. Every part is a
  `ComponentDeclWire` with its field schema, replication, default, and persist row;
  `ScriptDecls.parts` names the logical component and its members, so screens and
  diagnostics never see a part key.
- **A run reaches its entity's components through a frame table.** A component's code
  takes a pointer to one `i32` per component of the mod: the address of that
  component's state frame on the run's entity. The dispatch fills it for the component
  and everything it `needs`, so `hinge.toggle()` is a direct call with the same table
  and entity, and every frame it changed is written back when the run ends.
- **Handlers become systems.** Each component's handlers for one channel are one server
  system, in the declarations, with the component access and domains the handlers need.
  The system takes its events, opens a nested run per event (`journal.begin`), loads the
  target's state, calls the handler, writes the state back, and commits. A failed event
  undoes only its own run.
- **Events come from the host's channels, to declared handlers.** The handler system is
  declared in `ScriptDecls.handlers` with the kinds it handles: host events (block,
  world, request) by the mask's low half, entity events (`use`, `touch`, `died`) by its
  high half (script-host-access §1.1, as built). The engine fills the system's inbox, and
  an entity event arrives as a `HostEvent::Entity` record holding the postcard
  `EntityEvent`. Each record runs in its own nested run and is marked handled there: a
  record whose run fails is dropped with a strike, and the records the failed call took
  after it are delivered again. Nothing is subscribed at run time, so nothing has to be
  remembered across a reload or a restart. (The first slice subscribed through a
  runtime resource, which lost the events a failed call had taken; it is gone.)
- **The most specific handler runs.** A component may handle `use` once for players
  (`on use(player: Player)`) and once for anything (`on use(other)`); its dispatch gives
  a player's use to the first and anything else's to the second [D21].
- **Declarations are compiled, not computed at run time.** The backend builds the
  `ModDeclarations` value and encodes it with the schema-driven encoder at its envelope
  version; the `declarations` export returns the constant bytes. From declarations v16
  (the engine's D07) they claim the payload shapes the mod was built against: each
  `track` payload whose bytes cross a function the module imports (the contract's
  `sites`) or a resource one of its systems reads, with its shape's hash in this
  contract (`decls::payload_claims`). An engine whose shape of one differs refuses the
  mod at load, naming the payload, instead of misreading its bytes; a payload the mod
  never touches is not claimed. Against an engine before v16 the field is left out.
- **The package** is the mod folder the engine loads with `--dev-mod`: the component,
  `contract.toml` (written from the component's imports and the signature list), and the
  creator's own `mod.toml`, `data/` and `assets/`. Writes are atomic (a temporary file
  renamed into place, the summary before the component), so the engine's code watch never
  reads half a build.

## The debug section

The wasm backend writes `manifold.debug` (script-diagnostics §3.1) into the core module:

- one `file` record per source file: its path relative to the mod root, its SHA-256 and
  whether it is library code;
- one `function` record per function: its qualified name (`Counter.on_use`), file and
  line;
- one `lines` table per function: a row at each statement's first instruction, with its
  body-relative offset, line and column, so a trap anywhere in a statement resolves to
  that statement;
- one `site` per runtime fault and per `print`, so `diagnostics.failing` and
  `diagnostics.log` pass a number, not a string;
- one `label` per handler, task, timer, hook and stroke, for the cost marks.

The name section uses the same qualified names, so a host without the section still
names frames. Function numbers in the section are the core module's own: `wit-component`
embeds the main module unchanged, which the backend's tests check by extracting the core
module from the finished component and comparing indices. Offsets are recorded while
encoding each body, from `wasm-encoder`'s running byte length.

A runtime fault calls `diagnostics.failing(reason, site, subject)` before it traps, with
the entity the run is about as the subject (decisions, "Debugging"). A trap the compiler
did not foresee (a host trap, an out-of-fuel stop) still resolves to its statement
through the line table.

## Reload with state kept

The engine does the hard part (live-state-migration): a dev mod's component file is
watched, the new code is prepared off the tick, resident component values are migrated
to the new layout, and the swap happens at a tick boundary. The compiler's part:

1. **Compile on save, atomically.** `patina watch` (or the studio) recompiles from the
   database on each save and writes the package only if the mod compiles. A save with
   errors prints them and writes nothing, so the engine never sees it and the old code
   keeps running (done check 3).
2. **Keep state in the engine.** Because every `var` is a part field and memory is
   scratch, there is nothing in the guest to carry over; the engine's migration keeps
   every value.
3. **Keep identities stable.** Part keys, field names, system names, function ids and
   wait-site ids come from source names, never from positions, so an edit to one body
   leaves every other identity alone and the engine classifies the reload as `Code`.
4. **Persist versions are the compiler's job** (O5). The compiler keeps a shape ledger
   in the mod folder (`.patina/shapes.txt`, committed: one row per saved part and
   released persist version, `part version shape kinds`, where the shape is the fields'
   names and types as written and the kinds are what the engine is told each field is).
   A build only reads it (D09): a part whose newest row is its shape has that version;
   any other declares a draft of the next (the highest so far plus one, in
   `ModDeclarations.drafts`), the same draft through every save of a session, with `was`
   aliases from the source. `patina publish` builds with no drafts and, once the
   packer has written the archive, records them as rows. The ledger is parsed whole or
   the build stops with the line. The engine refuses a changed shape at an unchanged
   released version, so the compiler must never get this wrong.
5. **Explain refusals.** An edit the engine cannot apply live (an added component, a
   changed audience) is reported by the engine's code watch; the compiler predicts the
   common ones from the two declarations and warns at the edit (O5: the studio warns).
   The two declarations are this build's and the last build's of the session; a session
   that has built nothing yet reads the earlier one from the folder's component, which
   carries its shape in a custom section, `patina:reload-shape` (text; appended by
   `Db::build` after the component's last section; first line `patina-reload-shape 1`,
   then `uses`, `amounts`, and a `component`, `part` and `field` line for each). A
   component without the section leaves the comparison to the ledger.
6. **Build what the folder holds.** Every build reads every input again and records what
   it read; `patina watch` rebuilds when that record no longer matches the disk, once
   the files are still for a poll, and writes a file only when its bytes differ. A read
   or write that fails is said once and retried each second. Changes are seen by
   modification time and length, which is enough on NTFS and not on a file system with
   coarse stamps.

**Stack.** Code nests at most 256 levels (`patina_syntax::MAX_NESTING`), which the
parser guarantees for every tree it returns (deeper code is P0102), so no later stage
has a depth error of its own: each recurses at most that deep. Every host gives the
compiler `patina_syntax::COMPILER_STACK` (16 MiB): the command line and the language
server run it on a thread of that size (`BUILD_STACK`), and the compiler's wasm build
(`crates/patina-web`, for `wasm32-unknown-unknown`; `tools/web/build.sh`) is linked with
it by its `build.rs` (`-zstack-size=16777216`; the stack comes first in rustc's wasm
layout, so running out traps rather than writes over data). Each stage
may use a quarter of it, `STAGE_STACK`, on the deepest code, in a debug build:
`crates/patina-depth/tests/every_stage.rs` measures every stage on every deep shape
against it natively, and `crates/patina-depth/probe-wasm.sh` on wasm32. Measured on
2026-11-21, the dearest stage is the checker: 1,545 KiB on nested races in a debug build,
930 KiB in a release build, 756 and 378 KiB on wasm32 (`specs/compiler-depth.md`).

## Error reporting

- **One diagnostic type** for every stage: a severity, a stable code (`P0102`), a primary
  span (file, byte range, from which line and column follow), secondary labelled spans,
  a message, help text and quick fixes (each a set of text edits). This matches the
  corpus's expected errors (`line`, `token`, `message`, `help`, `fix`), so the ladder
  compares diagnostics directly.
- **The primary span is the token the corpus names.** Corpus mistakes say which token an
  error points at; the checker is built so its primary span lands there, not on the whole
  statement.
- **Messages follow the sketchbook's voice**: what is wrong in the creator's terms,
  then what to do (`` `clicks` is an int, so `+=` needs an int, but `"a"` is a string ``).
- **Errors do not cascade.** A name that does not resolve has the error type, which
  every later check accepts silently, so one mistake gives one error. Across stages the
  same holds by place: a later stage's diagnostic at exactly a syntax error's token
  (`component match { … }` is a keyword as a name, and not Capitalized) is the syntax
  error's, and the build drops it (`patina_db::said_once`).
- **Rendering is a consumer's job.** The CLI prints them with a source excerpt; the
  language server sends them as LSP diagnostics; the studio shows them in Problems.

## Test strategy

- **Unit tests per stage**: the lexer and parser over small inputs and round trips
  (the tree's text equals the file's), resolution and checking over snippets with expected
  diagnostics, PIR lowering checked by the verifier, the wasm backend validated with
  `wasmparser` and its debug section parsed back.
- **Snapshot tests** for the stable intermediate forms (PIR dumps, declarations), so a
  change in output is reviewed, not missed.
- **The conformance ladder.** `examples/` is the progress bar. Each rung is a set of
  corpus files and what must hold for them:
  1. parses (the tree parser, no errors);
  2. checks with no errors;
  3. its `mistakes/` give exactly the expected first diagnostic (line, token, message);
  4. compiles to a valid component;
  5. runs in the engine (a headless test drives it).

  `patina-corpus` reports, per rung, how many files pass. A rung's count only goes up;
  a drop fails the build. The pass rate across rungs is the compiler's progress.
- **Fuzzing and differential testing** (`crates/patina-fuzz`, [fuzzing.md](fuzzing.md)):
  no stage, the language server included, panics, hangs or overflows its stack on random
  and mutated text; generated programs give the same bits in the interpreter, with the
  optimiser off, as wasm in a second wasm interpreter, and as an oracle written from the
  reference. A bounded run is part of the tests; a long run is one variable away.
- **End to end in the engine.** A test crate outside the compiler's workspace (it pulls
  in the engine) compiles a mod, loads it in a headless server through the engine's mod
  test harness (`manifold-mod-test`, as an outside mod's tests do), and drives it: events
  in, state and messages out, a reload with state kept, a fault with its source line.
- **In the game.** Interactive checks run the native test game with the mod as a dev mod,
  driven by console scripts and checked from the frame strip and the log, as the engine's
  own smoke tests are.

## Spikes that could force a redesign

These are the language features most likely to break an assumption above. Each needs a
small, early experiment, and the architecture already leaves the room named here.

### `wait`: suspended functions that survive a reload

A `wait` pauses one call; the engine stores the call's frames (guest-runtime §2: `Frame
{ function, site, layout, locals }`) and resumes it in a declared task system.

- **Compiling it.** A PIR pass turns a function with `Suspend` points into a state
  machine: one resume entry per wait site, the locals live across a wait spilled into the
  frame's `locals` bytes (encoded with the same codec as state), and calls that wait
  becoming frames on the stack (M3). No stack switching is needed, which matters because
  the engine's memory is scratch.
- **Surviving a reload** (M4): a frame resumes in new code only if `(function, site,
  layout)` still match. The compiler numbers functions by qualified name and sites by
  position among the function's waits, and `layout` hashes the live locals' names and
  types, so an edit to other lines keeps all three. *As built:* sites are numbered by
  what they say, not by position (`wait 7s`, `KingOfTheHill.count_down()`, `#2` for a
  repeat), so adding a wait elsewhere in the function keeps the others' ids too
  (decisions, "Time and waiting").
- **The risk.** Liveness across `wait` inside loops and `wait first` (O4), the size of
  spilled frames, and `defer` running at a cancelled wait (H5). The spike compiles M2's
  minigame round loop and a `wait first` race, reloads mid-wait, and measures resume
  cost. If frames prove too large, the fallback is the engine keeping guest memory for
  waiting tasks (`kept`), which the engine supports but which costs a checkpoint per call.

### Generics and traits

Only the host's types are generic today (grammar, "Generics"); traits (X3) are used as
types and in queries.

- **Room.** The checker's type representation has type variables from the start (local
  inference already needs them), and PIR functions are monomorphic: generic code is
  instantiated per type at lowering, keyed in the database by `(item, type arguments)`.
  Trait calls across mods are host calls (`interop/calls`), which are dynamic anyway;
  traits within a mod are static calls after instantiation.
- **The risk.** Code size from instantiation, and trait objects (a list of `Freezable`
  holding several components) needing a vtable layout. The spike writes X3's freezable
  contract and a generic helper, and checks code size and reload behaviour when one
  instantiation's body changes.
  *As built* (the seventh slice, structs and traits through the grapple): a struct type
  is interned (`Ty::Struct`, its name and fields; a handle with the interner's
  generation, which a long-running process frees with `ty::collect` once nothing holds
  a type: the language server does between messages, since each edit of a struct's
  declaration interns a new shape), and a value is its fields' flat
  values in order, so PIR stays monomorphic with no new machinery: a field read is a
  slice of the value's locals. A struct's (or an `extend`ed type's) functions are
  checked and lowered as functions of a *holder* (`Holder::Struct`, `Holder::Extend`),
  the component-shaped table every body already belongs to, with the value as a first
  parameter `self`; holders make no parts. Calls on a struct value are static
  (`Pull.step`). Traits are signatures the checker matches against a struct's
  functions. The one generic form is a trait-typed parameter of a host function: the
  argument becomes `ToTrait` (the struct's name and its value as postcard bytes), and
  the backend instantiates per struct where the host needs one (each struct offering
  `Motion` gets its own step entry). Trait objects and a mod's own generic functions
  are not built yet (the freeze spell is the next rung for them).

### Predicted client and server halves

A `predicted on press` handler runs on the presser's machine and the server (P2, P3),
with `server { }` blocks only on the server.

- **Room.** One source handler becomes two PIR functions, split at `server { }`:
  the predicted half (callable, declared in `ScriptDecls.predicted_handlers`) and a
  server half that also runs the blocks. The effect checker already computes, per
  expression, whether it is predictable (P3, from `host.json`'s `predicted` column), so
  the split is a lowering decision, not a new analysis.
- **The risk.** Both halves must make bit-identical decisions (P7), so they must share
  code for everything outside `server { }`; and a reload must swap the client's copy
  (the engine does not yet swap a client's instance; live-state-migration, as built). The
  spike compiles the frost staff (`examples/scripts/12-frost-staff`) and diffs the
  predicted half's run against the server's.
  *As built* (the sixth slice): the halves are one function, not two. The engine calls
  the same predicted entry on the presser's machine (the mod's client instance) and on
  the server, and `server { }` lowers to `predicted.server-begin`/`server-end`, which
  answer "run" only on the server, so everything outside the blocks is the same code by
  construction and P7 reduces to the host's inputs (the call's body, aim and seed, what
  each machine stages, the session's tick rate). P3 is a pass over typed bodies
  (`patina_sema::predict`) using the host description's `predicted` column for host
  bindings and per-function summaries closed over calls for the mod's own functions;
  the same pass finds where each predicted effect is made, which the debug section
  carries (`effect` records) so a divergence names its line. The engine now swaps a
  client's own instance at a reload (script-host-predicted, leftover 1), and the slice
  proved it reaches the predicted code.

### Reloads that change fields

Adding, removing and renaming vars (O5) is the engine's live migration plus the
compiler's persist versions and `was` aliases.

- **Room.** The shape ledger (above) decides versions; `was` lowers to the persist
  row's aliases; `upgrade(old)` lowers to an upgrade function (`ScriptDecls.upgrades`)
  run in `pure` mode.
- **The risk.** Added components still need a restart in the engine as built, a var
  moving between audiences moves between parts and resets (O5 accepts this), and an
  unsynced component gaining its first synced var adds a part, which is an added
  component. The spike adds a `sync` var to a running component and records which
  edits the engine refuses, so the studio can warn before the save instead of after.
  *As built* (the fifth slice): all three held. `was` is the persist row's `was` list;
  `upgrade(old)` is one function per component the engine calls through
  `plugin-calls` (declared in `CallDecls` and `ScriptDecls.upgrades`), its `old.x`
  typed from the shape ledger's releases (D09: a draft's copies are carried by name and
  never upgraded); the compiler compares each build with what the game
  runs and warns at the line of an edit that needs a restart or resets values. An edit
  that changes a component's fields also unloads the old code at once, so a paused call
  whose wait changed in the same edit is lost; `on load` restarts it.

### Also watched

- **Unique values** (A6): moves and "can't vanish" need a flow analysis on typed bodies.
  Its home is the checker; it changes no other stage.
- **Text and translation** (C11): collecting `text` literals into the mod's catalog is a
  query over typed bodies, and `{expr}` interpolation is a `LocalizedText` with
  arguments; the slice sends literals with the engine's plain key.
- **Calls between mods** (X4): a call is a host call through `interop/calls` with a
  stable function id and a signature hash, both derived from source names, which the
  stable ids above already give.

## The first slice

The click counter, end to end. Its subset, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `component`; `sync var` and `var` members; `on <event>(<name>: <Type>)` handlers; `let`, assignment and compound assignment, `if`/`else`, expression statements; int, bool and string literals, names, unary and binary operators, member calls with bare and labelled arguments |
| Checking | `int`, `bool`, `string`/`text`, `Player`; inference from starting values; bare member access; the local-shadows-member rule; operator and assignment typing |
| PIR | state loads and stores, runs, arithmetic with checked faults (`%` and `div` by zero), one host binding |
| Wasm | the bump allocator, `cabi_realloc`, the canonical ABI for the imports used, the name and debug sections |
| Manifold | one component with a synced part, the `use` event through one subscription, `Player.tell`, declarations, the package, persist version 1 |
| Driver | `patina build`, `patina watch` |

Everything else in the language (floats, units, generics, traits, lists and maps,
closures, `wait`, modules, the standard library, the optimiser, the language server) is
left for later rungs. [The slice report](slice-1-report.md) records what was verified.

## The second slice

The locked door (`examples/scripts/01-door`). What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `needs`, `event`, `pub fn` and `fn` with parameters and results, `emit`, `if` as a value, asset literals, quantities, `enum` and `host` prelude items |
| Checking | settings with constant defaults (literals, units, assets, enum cases, `entity.model.part(…)`); `needs` and calls into another component's `pub fn`; own functions; floats, angles and times, a bare `0` taking its unit; enum cases; the host prelude's types, fields and functions; asset literals against the mod's catalog; filtered and unfiltered handlers of one event; the designed messages of the door's five mistakes |
| PIR | `f64` (and `f32` for host arguments), the frame table, calls between components, `if` values, int overflow faults |
| Manifold | declared entity-event handlers, settings parts and their metadata, a dispatch per component, the inventory query, a part's turn (an entity op) and a sound at an entity |
| Driver | the asset catalog from the mod's data and its `--with` mods |

[The slice-2 report](slice-2-report.md) records what was verified.

## The third slice

The coin and the coin purse (`examples/scripts/02-coin`), and the engine gaps the door
found. What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `pub amount`, `pub event`, `pub component`; `with` after a type; `fails` after a result; `try`, `??` (with a value, `return` or `fail` on its right), `match` with `.case`, `name: Type`, `else` and `_` arms; `.case` where the enum is known; `fail` |
| Checking | amount types (`Coins.mint`, `merge`, `split`, `burn`, `value`; an amount var starts at `Coins.zero` and is never assigned or added to); functions that fail and the three ways to handle them, a failing call nobody handles being an error; another entity's component (`player.CoinPurse`), required by a `with` on the parameter; `on need.event` and own events; the designed messages of the coin's three mistakes |
| PIR | `Amount` ops (drafted host calls with a status for `.not_enough` and `.busy`), `Emit`, nested runs (`RunBegin`/`RunEnd`) around calls that can fail, frames saved and restored by the backend, calls on other entities through the backend's `patina.remote.<fn>` entries, results with a status first for functions that fail |
| Manifold | `manifold:item/amounts` with cells (`<mod>:<component>` and the var's name) and an owner part's `U64` mirror (`ScriptDecls.field_roles`); the amount kind declared as data (`data/amount_kinds/<name>.ron`, written with the package); the `touch` event; dispatch by event (use, touch, script events by key) with `with` checked on the other entity; `emit` through `messages.raise` and handlers hearing `HostEvent::ScriptEvent`; `has_tag` through `entity.has-tag`; despawn and turns checked at the call (`entity.check-ops`), late refusals logged from `entity.take-results`; asset settings as `AssetRef` with a picker, defaults as `default_data`, ids turned back into keys (`entity.asset-key`) |
| Driver | data files a build declares are written with the package |

**Calls on other entities.** `player.CoinPurse.earn(1)` is a call into a function of
the mod's own component on another entity. PIR calls `patina.remote.CoinPurse.earn(
handle, id, params…)`; the backend writes that entry: it reads the parts of every
component `CoinPurse` reaches on that entity through the bundle the handler system keeps
in a global, fills a frame table of its own, calls the function, and writes the parts
back when the call succeeds. An entity without the component fails the run. The callee
runs inside the caller's run, so its amounts, events and failures are the caller's
run's.

**Calls that can fail.** A function that `fails E` returns its status first (-1 for
success, else the case of `E`). Its caller opens a nested run around the call and saves
the run's frames first (`patina.frames.save`); a failure rolls the nested run back and
restores the frames, so a failed call leaves no trace (A2). `try` returns the status
up; `??` and `match` branch on it.

[The slice-3 report](slice-3-report.md) records what was verified.

## The fourth slice

The round-based minigame (`examples/scripts/03-minigame`, king of the hill): the `wait`
spike. What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `while`; `for x in [ … ]`; `defer { }`; `if let x = v`; `wait <time>`, `wait until c`, `wait first { arm => … }`; `start f()`; `x?.f()`; list literals; a parameter's default (`as: Style = .chat`, in the prelude) |
| Checking | the mod's own enums (`enum Phase`) and enum vars; `match` over an enum (statement or value, every case); optional types (`Task?`, `Team?`), `none`, `if let`, `?.`; `Task` and `start`; which functions wait, as part of their signature (theirs and their callers'); where a wait may stand; time vars and `-=` on quantities; text with `{values}`; an enum's `.name`; the `world` scope, its `players.count` and `tell(…, as:)`; world events (`player_joined`, `player_left`); the minigame's three designed mistakes |
| PIR | resumable functions (a mode after the parameters, a status before the results); sites named by their text; a resumed call skipping to its site through guards on each statement's range of sites; live locals spilled into the frame with the state's postcard codec, decoded on resume; `wait first` (times, `until` conditions, one call that waits); `defer` at a block's end, at `return` and at a cancelled wait; `while` and `for` loops; string building |
| Manifold | the task runtime (the frames being resumed and the ones pushed, the wake), `start` (`tasks.start`, the owner the started function's component), the task system (`take-due`, a nested run per task, `pause` or `finish`), `task.cancel()`; the world handler system (host events on the world's carrier, found with `scope-carrier`); `world.tell` to the world in a style; the wait sites and the task system in the declarations (`ModDeclarations.tasks`, `runtime.tasks`) |
| Engine | world components declared in data (`data/scope_components/`), attached to every world's carrier |

**A function that waits.** `KingOfTheHill.count_down(ctx, entity, id, mode) -> status`.
With `mode` 0 it runs from the start; with 1 it takes the next frame of the task being
resumed (`patina.task.next_frame`), decodes the values its site keeps and sets `rs`, the
site it resumes at. Every statement runs only when `rs` is 0 or its range of sites holds
`rs`; a loop's condition and an `if`'s are evaluated only when running, and resuming
picks the branch holding the site. At its site, a resumed wait clears `rs` (or, when the
task is being cancelled, runs the `defer`s in reach and gives status 2); a running wait
sets the wake, encodes what its site keeps into a frame, pushes it
(`patina.task.push_frame`) and gives status 1. A call that waits does the same after its
callee gives 1, so the frames pile up innermost first and the task system pauses the task
with them outermost first.

[The slice-4 report](slice-4-report.md) records what was verified.

## The fifth slice

Reloads that change fields, on the minigame: the spike of the same name. What it added,
by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `was name, name` after a var; the `upgrade(old) { … }` member |
| Checking | a var's old names (free, given once); an upgrade's body: `old.x` typed from the shape ledger, read only with `if let` or `??`, no world, sets only plain vars; `on load` (the prelude's `load` event); `round`, `floor`, `ceil` |
| Database | persist versions before the bodies are checked, so an upgrade sees the older shapes; the reload check against the last build (else the ledger): `P0970` needs a restart, `P0971` resets values, `P0972` drops a var |
| PIR | `old.x` as a call of the upgrade's getter (whether it was there, then the value); `??` and `if let` over it; an upgrade marking each var it sets; `f64.floor` and `f64.ceil` |
| Manifold | `was` in each part's persist row and its `upgrade` flag; the upgrade's entry (decode `UpgradeCall`, run the body over starting values, encode `UpgradeAnswer::Set` with the part's set vars); the `plugin-calls` export and the guest world that has it; the upgrade in `CallDecls.functions` and `ScriptDecls.upgrades`; the task system taking `tasks.take-lost` first and running each owner's `on load` once |
| Engine | a lost paused call wakes the live code's task system, and only the live code takes it |

**An upgrade.** `KingOfTheHill.upgrade(ctx, entity, id)` is lowered like a handler over
a frame of the component's starting values (settings at their defaults: an upgrade has no
world). Its entry, `patina.upgrade.KingOfTheHill(args, len) -> (answer, len)`, decodes the
engine's `UpgradeCall` by hand (the host bundle has no schema for it): each old field the
upgrade can read and whose wire kind fits goes into a block of memory the getters
`patina.upgrade.old.KingOfTheHill.<name>` read; anything else is skipped. It then runs the
body and answers `Set` with the vars of the part the call names that the body set. The
engine pre-fills the new record by its rules, so a var the upgrade leaves alone keeps
what the rules gave it.

[The slice-5 report](slice-5-report.md) records what was verified.

## The sixth slice

The frost staff (`examples/scripts/12-frost-staff/frost_staff_predicted.pta`): the
predicted-halves spike. What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `predicted on press(@action)`; a value among a handler's parameters (the action); `server { }`; `if let name: Type with C = value`; `distance` and `m`, `cm`, `km` |
| Checking | `press` and `release` events and input actions in the catalog (`data/declarations/actions.ron`); `holder`; the prelude's aim, trace, hit, point, cue and reaction cooldowns; optionals of plain values (`int?`, `time?`, `Entity?`) with `Some`, `??` and `?? return` over them; `old.x` as an ordinary `T?`; an `if let`'s narrowing with `with`; a handler that waits (its body becomes a function it starts); a first argument labelled with its parameter's name; components every player carries (from the player archetype's data); P3 (`patina_sema::predict`) and the effects predicted code makes |
| PIR | flagged optionals (`[present, value…]` unless the type has a value it never takes); `server { }` (`patina.predicted.server_begin`/`_end`, ended before a `return`); `if let … with` through `patina.has.<C>`; `f32` reads and writes (`F32BitsToF64`, `F64ToF32`, `F64Bits`); effect records |
| Manifold | the predicted entry (`patina.predicted.<handler>`: decode `ReactionCallWire`, keep the aim in a state block, load the presser's frames from the call's bundle, run, write back what changed); `plugin-calls` dispatching upgrades and predicted handlers; `ScriptDecls.predicted_handlers` and `CallDecls` entries marked predicted, with their component access; settings parts replicated for components a predicted handler reaches; `entity.trace` from the press's eye; `local-cues.play-sound` in predicted runs, a sound event at a point elsewhere; reaction cooldowns in the mod's names, their time in ticks at the session's rate; `entity.aim-of` for `entity_within`; asset settings that keep their default where the host can't look a key up |
| Debug section | `kind 7 effect`: a predicted handler's effect (synced write, cooldown, tag, motion, cue), its key and field, and where its code makes it |
| Engine | a predicted run stages every script part of its mod the presser's body carries, and reads the session's tick rate on the presser (with the fork's predicting test client and divergence lines, slice-6 report) |

**A predicted handler.** `FrostStaff.press@game:cast(ctx, entity, id)` is lowered like
any handler. Its entry, `patina.predicted.FrostStaff.press@game:cast(bundle, args,
len)`, is reached through `plugin-calls` by the function id of
`<mod>::FrostStaff.press@game:cast`. It reads the `ReactionCallWire` (the eye and view
direction go into the state block whose address is the predicted global), sets the
bundle global (so a remote call inside `server { }` reaches other entities), reads
every part of the components the handler reaches on the presser's body from the call's
bundle (a part the machine doesn't have, such as the server-only part on the presser,
keeps its starting values, which P3 guarantees predicted code never reads), runs the
handler and writes back each part that changed. On the presser those writes become the
engine's field patches, the prediction; on the server, the truth.

[The slice-6 report](slice-6-report.md) records what was verified.

## The seventh slice

The grapple (`examples/scripts/08-grapple/grapple.pta`): structs and traits, and
motions predicted on both machines. What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `struct Name: Trait { field: Type [= default] … fn … }`, `trait Name { fn sig [=> value] … event … }`, `extend Type { fn … }`, `client component` and `: Traits` after a component's name (parsed), a function signature with no body (a trait's), a host event named in several words (`entity.motion.ended`), `18m/s` |
| Declarations | a mod's structs, enums whose cases carry values and traits join the prelude's in one pass (`prelude::declare_types`), each struct or enum once the types it names are known; what each struct offers |
| Checking | `Ty::Struct` and `Ty::Payload` (interned), `Ty::Speed`, `Ty::Trait` for a trait-typed parameter; struct literals (every field labelled, a value named as its field written once, defaults filled), field reads, calls on a struct value or an extended type's value (`holder_call`); a holder's own fields and functions by bare name; "computes only" in a struct's functions (P0440); `.case(values)` of an enum with values; `Vec3` members and arithmetic; rates; a struct passed where a trait is wanted (`ToTrait`, P0423); trait conformance (P0425, P0426); `predicted on entity.motion.ended`; the grapple's designed P3 wording (P0835 at the function's name, P0838 with "Remove the wait") |
| PIR | flat structs and enums with values (`field_span`, `case_span`); `Field`, `StructLit`, `CaseValue`, `VecOp` (`f64.sqrt`, deterministic); place arithmetic per component; `ToTrait` as a name and postcard bytes (`postcard_out`); frame slots of several cells (`Stored::Cells`) for a `Vec3?` or a struct var |
| Manifold | motion kinds (`ScriptDecls.motion_kinds`, a `patina.motion.<Struct>` entry per struct offering `Motion`: decode `MotionStepCall` into the struct, a `Body` and a `StepInput`, call `<Struct>.step`, answer `MotionStepAnswer`); `entity.motion.start(m, until:)` through `motion.start` or `start-until-released`, `.after(t)` as steps at the session's rate; `entity.motion.stop`; `make_noise` through `brain.make-noise`; the predicted handler of a motion's end (trigger `MotionEnded`, its reason back to a `MotionEnd` case); a cooldown on any body (`cooldown-ready-of`, `start-cooldown-of`); optional records and records in parts (field kinds `Option`, `Record`, `Enum` with fields; the cell codec) |
| Debug section | `effect` records for a motion's start (its kind's key) and stop |
| Engine | one set of entity volumes on both machines; reaction cooldowns from server code; `motion.start-until-released`; `brain.make-noise`; `MotionStepCall.dt`; divergences that name the var; the predicting test client's movement (the slice-7 report) |

**A motion step.** `Pull.step(ctx, entity, id, toward.x, toward.y, toward.z, speed,
body…, input…) -> (case, velocity…, why)` is an ordinary function of the `Pull` holder.
Its entry, `patina.motion.Pull(args, len) -> (answer, len)`, is reached through
`plugin-calls` by the id of `<mod>::Pull.step`; the movement code calls it every step, on
the server and in the owner's prediction and replays, in the engine's compute-only mode.
Both machines run the same wasm on the same inputs, so they decide alike to the bit.

[The slice-7 report](slice-7-report.md) records what was verified.

## The eighth slice

The freeze spell (`examples/scripts/09-freeze-spell`): a trait as a value's type, across
mods. What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `[Type]` (nested at most four deep), `mod.Type`, a case's values in a pattern (`.go(steps, fast: f)`, `_`), `pub enum` |
| Declarations | a mod's `pub` surface as one value (`sema::Interface`, from `Db::interface`): its `pub` enums, structs and traits as text, checked by a dependent as a file of declarations of its own (`deps/<mod>.pta`); `declare_types_from` over the mod's files and its dependencies' surfaces, each name with the mod it is from; what each component offers (`ComponentSig.offers`); a trait's defaults copied to the offerers that leave them out (`FnSig.default_of`); a trait's events merged into the offerer's |
| Checking | `Ty::Thing` (a trait as a value's type) and `Ty::List`; `world.all` (`ExprKind::Query`), a call through a trait (`TraitCall`), `.entity`, `.position`, `.count`, `for … in` over a list; `match` on a case's values (`Pat::CaseOf`) and on what an entity is (`Pat::Player`); things live inside one run; a press without `predicted` is a server handler; the predict pass refuses `world.all` and trait calls |
| PIR | a thing is three `i64`s (handle, lasting id, the offering component's type id), 24 bytes in a list; a list is a pointer and a length into scratch memory; a trait call lowers to `patina.trait.<Trait>.<fn>` and a query to `patina.query.trait.<Trait>` or `patina.query.component.<Component>`, with the frames written back before and read again after |
| Manifold | the switch per trait function called (own offerers directly, others through `calls.call`); the queries (one `entity.offering`, by a trait's key and shape or by component types; its rows are the list); an entry per offered function behind `plugin-calls` (`patina.offer.<Component>.<fn>`), and the offers in `CallDecls`; what the mod has to do with each trait other mods can name (declares, offers, uses), with the id of its shape, in the declarations' `traits`; values across a call as postcard (`wire`); a server press as a relay (a hidden predicted handler that raises a hidden event); the reload shape's `offers` |
| Driver | the surfaces of the mods under `[deps]`, read from their `--with` folders through the same reads as the mod's own scripts |
| Ladder | a folder whose `mod.toml` sketches several mods is built as those mods |
| Engine | `calls.offers`, then `entity.offering` and `traits` in the declarations (built by the engine session) |

**Identity.** Two mods that have never heard of each other agree on a trait's functions
by hashing names from the trait's source: `<trait's mod>::<Trait>::<fn>` for a function,
and, for "offers this trait", the trait's key `<trait's mod>::<Trait>` with the id of
its shape, declared by every mod that declares, offers or uses it; the shape spells
every function's types by their structure. Nothing in a thing or in a table is a
position, so a reload of either mod leaves both meaningful, and a mod built against
another shape of the trait is not found rather than called with the wrong bytes.

**Inside a mod there is no table.** A trait call is a compiled switch on the thing's
component type id; a function that takes a thing is one body.

[The slice-8 report](slice-8-report.md) records what was verified, the ids exactly, and
what each part costs.

**What a call touches (the follow-up, [slice-8-costs](slice-8-costs.md)).** The checker
summarises every body (`sema::access`): the vars it reads and writes, the components
whose settings it reads, whether its code can reach beyond its own entity, each closed
over the functions it calls; what it does not model exactly is "everything". The
backend goes by it wherever a component is entered from outside its own run (a call
onto another entity's component, another mod's call of an offered function): a load is
made for exactly the parts the function reads (`patina.frames.load.<c>.<reads>.
<writes>`), only the parts it may change are compared and written back, and an offered
function declares the same parts to the engine. A call site asks the callee's guard
(`patina.guard.remote.<fn>`, `patina.guard.trait.<Trait>.<fn>`) whether the caller's
own frames must go to the host around the call: not for a callee whose code stays on
its own entity, unless that entity is the caller's. A mod with no such entry has the
frames code it always had.

**The wasm backend keeps a value on the stack** when it is set once and read once by
the next instruction (`Emit::held`), and declares locals in runs. The interpreter runs
the IR and cannot see what the backend emits, so `patina-wasm/tests/held_values.rs` pins
it instruction by instruction, and the engine end-to-end suite is the test that the
emitted code runs.

**`patina build --ship`** writes the component without its two names sections
(`patina_wasm::ship`); `manifold.debug` and `patina:reload-shape` stay.
`patina publish --strip-debug` drops `manifold.debug` too (`patina_wasm::ship::shipped`).

## The ninth slice

The tower defense (`examples/scripts/04-tower-defense`): timers, lists as values, ranges,
spawning, and entities that are kept. What it added, by stage:

| Stage | The slice handles |
|---|---|
| Syntax | `on every <expr>`, `a..b` after `for … in`, closures (`x => expr`, `(a, b) => expr`), a rate literal (`2/s`) |
| Declarations | a handler's interval (`HandlerSig.every`) and the function a timer's code becomes (`FnSig.timer`: a plain function, named by the interval as written); settings that point at placed things and prefabs (`SettingSig.with`, `named`, `carries`); an event's values (`EventDecl.params`); functions made for another entity's var (`FnSig.getter`) and for a call held for a new entity (`FnSig.held`); a mod's own type over an engine type's name |
| Checking | `Ty::Rate` and its arithmetic; the timer's function (`check::timer_run`: the interval, read first, then the code when the host says it runs); ranges and the loop that cannot end; lists as values and the list functions (`ExprKind::ListFn`), closures in place; why each `T?` might be none; `nearby`, `count`, `spawn` and what a spawned local may do; the world's own component from an entity; `?.` through a component |
| PIR | list functions as loops in the calling function; a range loop and what a wait in it keeps; `Inst::Emit` with values; an entity in a frame as its lasting id alone (`Piece::Handle`, found again through `task_rt::AGAIN`), a player as their id (`Piece::Player`), an `Entity?` var as the engine's reference |
| Manifold | timers: on the engine's entity timers (`timers.rs`: the timer system `patina.sys.timers`, a function for each timer, the interval read before the code and answered to the engine after it, no code for an interval that is no time above zero, the stop at one of the tick's limits; declared as `entity_timers` and `timer_system`); spawning (`reserve-ids`, `SpawnAs`), a placed thing's place, the world's carrier, the path follower's three bindings; events with values and a placed thing's events; `again`, the entity-var functions and a kept player found by id; the settings' controls (`Asset { with }`, `Rate`) |
| Ladder | folder 04, with the base library's stand-ins from `tests/mods/patina-towers` |
| Engine | nothing asked for; three defects found and reported (the slice-9 report, section 1) |

**A timer is the engine's.** The engine keeps when each runs next, saved with the
entity, and calls the mod's timer system only on a tick with one due; a live edit to a
timer's body is the same timer running new code, and an interval rewritten is a new
one. (Until the engine had entity timers a timer was a paused call: a function that
waited, a start, a start-up pass and a hidden saved field for each.)

**What is kept of an entity is its lasting id.** A handle is good inside one session;
a frame or a var that outlives one holds the id and asks for the handle again.

[The slice-9 report](slice-9-report.md) records what was verified, what each part costs
in bytes, fuel and time, and what happens at the engine's limits;
[limits.md](limits.md) is the same for a creator.
