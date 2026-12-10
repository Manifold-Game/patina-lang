# Proposal: a host-neutral Patina core, and Manifold as one host

**Status: built (2026-12-07), on `exp/agnostic-core`.** The owner asked for the split and
settled its four fixed points (below).

**Outcome.** Patina's core names no host, and three hosts run it: the toy (data only, the
core's test host), Bevy (data and a small plugin, in its own repository) and Manifold (a
dialect and a backend of its own, in its own repository). Every Manifold program compiled
byte-identically through the split (stages 0 to 11); the deliberate changes after it
(readable messages, host-neutral names, interface format v2) were each classified by the
compatibility oracle against their cause. Generic hosts got paused calls, events, carried
state and swapped code; mods in any language call each other through Patina interfaces
([the mod-interfaces proposal](2026-12-07-mod-interfaces.md)). What a data-only host still
can't do, and the plan for each, is on [the status page](2026-12-07-agnostic-core-status.md).

The rest of this document is the design as proposed, written from
[three read-only audits](agnostic-core-audits/) of `main` at 207b5c6a (the surface language,
the checker, and the backend and tools), and [the stage log](#stage-log), where each stage
records what it built.

## Why

Patina was built for Manifold, and it shows. The grammar has `component`, `block`, `item`,
`brush`, `gizmo`, `sync`, `predicted`, `server`, `amount` and `unique` as words. About a third
of the checker is game rules. The backend, the CLI, the language server and the incremental
database all hold Manifold's backend directly. The wasm output carries a `manifold.debug`
section.

An engine-neutral Patina that other engines can host has two payoffs. Bevy developers could
use it for mods or whole games, and every outside user and contributor improves the language
Manifold runs on. This proposal makes Manifold one host among several, without changing a
byte of any Manifold program.

## Fixed points (owner, 2026-12-06)

1. **Source compatibility.** Every Manifold Patina program compiles unchanged, with the same
   diagnostics and the same output. Game words become words the host declares. The core
   grammar and checker know none of them by name.
2. **Proof.** A small headless non-Manifold host, the *toy host*, is the acceptance test. A
   Bevy host follows.
3. **Layout.** The Manifold layer moves to its own repository, `patina-manifold`. The core
   repository (`patina-lang`) must not depend on it in any way: not as a dependency, not as a
   dev-dependency, not through `include_str!`, and not in the CLI, language server or db.
4. **Process.** Experimental branches only. Branches are pushed; no pull requests, no merges.

## The shape: a host is data plus two optional plug-ins

A **host** is the program that embeds Patina: an engine, a game, a tool. The core sees a host
through three things, from the most to the least declarative.

| Layer | What it is | Who needs it |
|---|---|---|
| **Host bundle** (`patina-host`) | Data: `host.json` (types, members, effects, and the new `surface` section), WIT packages and a prelude `.pta`. | Every host. A data-only host is a complete host. |
| **`Dialect`** (`patina-sema`) | A Rust trait for checker rules too semantic for data: definition-file joins, flow analyses, host forms. | Hosts with rules beyond the tables. Manifold has many; the toy host has none. |
| **`HostBackend`** (`patina-db`) | A Rust trait for lowering names, extra build steps and linking/packaging. | Every host that emits code. Core ships a generic one driven by WIT. |

Each layer's default is the empty case. A host goes from data only, to data plus a dialect,
to a full backend. Bevy should need only data and a thin backend.

### Surface: the parser stays word-agnostic

The parser learns no host words and no host profile. Each game construct is recognised from
the shape around its word, so parsing, formatting, fuzzing, the corpus runner and the
language server's syntax features need no host.

The surface audit checked every construct for this. A word that opens `Name {`, a word that
opens a member, a word that opens a block statement (`server {`), and a word in a trigger
(`on request sell(…)`) can all be read without knowing the word. Two shapes needed a rule:

- **A1.** `on every <expr> {` and `on request sell(…)` have the same shape. **`every` stays a
  core word.** Any other `on <word> <name>(…)` is a host *trigger family*.
- **A2.** `sum amount: int` and a labelled parameter `for length: time` have the same shape.
  The parser reads both as "word then name". Sema decides from where it stands: on an enum
  case's field the word is a modifier, and on a parameter it is a label.

The tree replaces kind-specific nodes with generic ones:

| Generic node | Replaces |
|---|---|
| `KindItem` | `component`, `block`, `item`, `brush`, `gizmo`, `amount` and `data` items |
| `Modifier` | `sync(…)`, `unique`, `sum`, `any`, `merge .rule` |
| `ContextBlock` | `server { }` |
| `TriggerFamily` | `on request …` |
| `TriggerOption` | `chance:` |
| `VarClause` | `merge` on a var |

`SourceFile::kind_items()` is the one view. The legacy recogniser (`patina-syntax/src/parser.rs`)
is deleted, not ported. Recovery anchors and reserved-word errors only change in files that
already fail to parse. The profile's `reserved` list keeps today's messages.

### The host profile: `surface` in host.json

`patina-host` reads a `surface` section into a typed `SurfaceProfile`. Sema and the language
server read it after parsing; the parser never does. The section lists:

- **Declaration kinds.** For each: its word, its semantic class, its implicit receivers
  (`block`, `item`, `holder`), the members and modifiers it allows, the events it hears, the
  functions it requires, and its handler forms.
- **Modifiers.** For each: its word, what it attaches to, its argument shape and its class:
  sync audience, linear, conserved, merge.
- **Contexts and sides.** `server`, `client`, `editor`, `predicted`. Each comes with an effect
  table (`effect atom → allow | refuse(code, template, fix) | own carrier only`).
- **Trigger families and options, and var clauses.**
- **Type representations.** The `host type` representation words, the host's built-in handle
  types (`Entity`, `Player`), literal types (the clock literal) and unit dimensions.
- **Reserved words, and message words.** The words are the nouns core messages fill in:
  `component`, `engine`, `setting` and so on.

JSON, not prelude syntax, carries these tables. A Bevy plugin or headless host can generate
JSON without a Patina parser. The prelude keeps the signatures. The existing `kinds` field in
host.json means host *types*; it is renamed `types`.

The Manifold profile is data the Manifold layer ships. Its words reproduce today's spellings
and messages exactly.

### The checker: core rules, profile tables, and one `Dialect` trait

Sema keeps the language: types, generics, traits, control flow, `wait` and tasks, modules,
events, computes-only, unique-value flow and the effect machinery. Game rules move to the
Manifold layer, about 17,700 of sema's 52,400 lines. They become one of two things:

- **Profile tables,** where the rule is a table: kinds and their members, sides' effect
  verdicts, sync modifiers, linear and conserved values, unit dimensions, handler forms and
  allowlists of host members.
- **The `Dialect` trait,** where it is not. That covers block and brain definition-file joins,
  property range analysis, predicted divergence, request taint, timer desugaring, item merge
  rules, editor handle ties, act-as-player reachability and the host forms: spawn `with:`,
  analytics, screens and loot.

```rust
pub trait Dialect: Sync {
    fn profile(&self) -> &HostProfile;
    fn item(&self, cx: &ItemApi, kind: KindId, node: &SyntaxNode, sig: &mut UnitSig, out: &mut Diags);
    fn mod_signatures(&self, m: &mut ModSigs<'_>, assets: &Assets, out: &mut Diags);
    fn enter_body(&self, head: &BodyHead<'_>) -> BodyStart;
    fn resolve(&self, cx: &mut BodyApi<'_>, q: Query<'_>) -> Option<Expr>;
    fn effect(&self, cx: &mut BodyApi<'_>, atom: &EffectAtom, at: TextRange);
    fn finish_body(&self, cx: &mut BodyApi<'_>, body: &mut TypedBody);
    fn mod_bodies(&self, m: &ModBodies<'_>, sums: &Summaries, out: &mut ModOutputs);
    fn surface_marks(&self, item: SurfaceItem<'_>, sums: &Summaries) -> Vec<Mark>;
}
```

Rules for the trait:

- **Plug-ins see narrow facades.** They get `ItemApi`, `BodyApi`, `ModSigs` and `ModBodies`,
  never `Cx`. The per-body game state (about 25 flags in `Cx` today) becomes the plug-in's own
  opaque state, returned by `enter_body`.
- **Hooks are called at leaves,** never inside the recursive descent. They are
  `#[inline(never)]`, which keeps the nesting stack budget (call K, `check.rs:7-15`).
- **Core owns one effect-summary engine.** `summarize<L: Lattice>` gives per-function first
  sites of each atom, closed over the mod's calls. It retires the seven copies of that fixpoint
  loop: predict, client, hooks, access, screen_values, `held_calls` and `mark_waits`.
- **`UnitSig`** (today `ComponentSig`) has an `ext` slot for kind data. `FileItems::shape()`
  hashes it, so incremental rebuilds stay correct.
- **`DataOnlyDialect`** is the default. It implements every hook as "nothing", which makes a
  data-only host complete.

**Diagnostics keep their exact text.** Rules that move keep their `Diagnostic::error(...)`
construction verbatim, with the same code literal and the same `format!`. The plug-in declares
its codes in `HostProfile.codes`, and core asserts in debug builds that no code is owned twice.

Core rules whose messages name a host word fill it from `profile.words`. Plural and article
agreement uses a phrase table, not string surgery.

Some codes are raised from both sides: P0201 and P0501–P0503 and P0506. They stay core-owned,
with shared constructors. Code numbers never change. The error index splits per repository.

### Types and the typed tree

The IR audit and the checker audit agree on four changes:

- `Ty::Player`, `Ty::Entity` and similar become host handle types: `Ty::Host(HostTypeId)`,
  declared in the profile.
- `Ty::Amount` becomes a host-declared conserved type.
- The `Repr` game variants become host-declared flat layouts.
- THIR game nodes become `Node::Host(HostNodeId, …)`, which the dialect and the backend
  interpret.

### Lowering and the backend

`patina-ir` loses its Manifold names, through four mechanisms:

- **`Names` hooks the backend fills.** These replace the `"guest:*"` targets, host-only entry
  names, `pure`, `sited`, `here`, `text`, `watch` and `kept`.
- **Host-declared flat layouts.** These replace the hard-coded Player, Hit, Stack and BlockPos
  layouts.
- **Host-declared sides.** `server { }` lowers through the side's declared begin and end
  calls, not predicted begin and end by name.
- **An opaque `Inst::HostOp`.** It replaces `Inst::Amount` and `Inst::World`, and the
  effect-record kind 7.

As built in stage 5b: what lowering does for a member is the profile's `lowering`
section, not a `fill_names` hook (the backend-less front end lowers with the profile
alone); conserved values stay a core instruction (`Inst::Conserved`), and `HostOp`
replaces only `Inst::World`; effect records are opaque host debug records
(`HostRecord`). The stage 5b log gives the reasons.

`patina-wasm` takes the debug section's name from the host (`AssembleOptions.debug_section`).
Manifold keeps `manifold.debug`, which the engine reads by that name. Other hosts default to
`patina.debug`.

The prelude comes from the host bundle. `patina-interp/src/front.rs` stops `include_str!`-ing
Manifold's prelude, and the language server stops naming `"manifold.pta"`.

```rust
pub trait HostBackend: Send + Sync {
    fn id(&self) -> &str;
    fn bundle(&self) -> &HostBundle;
    fn dialect(&self) -> &dyn Dialect;
    fn debug_section(&self) -> &str;
    fn fill_names(&self, names: &mut Names, m: &ModView);
    fn prepare(&self, m: &ModView) -> Result<HostPrep, Vec<Diagnostic>>;
    fn link(&self, input: &LinkInput, prep: &HostPrep) -> Result<Linked, String>;
    fn data_files(&self) -> Option<&dyn DataFileSupport> { None }
}
```

The db holds an `Arc<dyn HostBackend>`. `build_all` keeps only parse, items, check, lower,
cache and link. Its Manifold steps (about 1,900 lines) move behind `prepare` and
`fill_names`:

- amounts;
- brains;
- persist versioning by parts and the shape ledger;
- kept assets;
- live reload features.

`BodyRef` moves to core. `Linked` becomes `{ component, core, pir, files, sections }`.

**Generic code moves into core** (about 5,000 lines of `patina-manifold` today): the postcard
codecs, `wire`, `start`, the link tail (inline, runtime libraries, assemble, componentize), the
rewrite walk, and the atomic-write and custom-section helpers.

**Core gains generic canonical-ABI lowering.** It works from WIT and host.json alone, with no
bespoke `Lowering` variant per member. Today all of Manifold's ~100 bindings are bespoke. This
is the largest piece of new core work, and the toy and Bevy hosts need it. Manifold may keep
its bespoke lowerings. Moving them onto the generic path later is an optimisation, not part of
this split.

### The tools: binaries register hosts

The core library knows no host. `patina-cli` (the driver, session, disk, watch, fmt and the
language server wiring) exposes `main_with(hosts: &[&dyn HostFactory]) -> i32`. A
`HostFactory` finds a host bundle from a path, an env var or an installed SDK, and says whether
it claims a project: by manifest name, or by a `[package] host = "…"` key. `--host <id>`
overrides the choice.

- **Core repository:** the `patina` binary is `main_with(&[&ToyHost])`.
- **Manifold repository:** its binary is still released as `patina`, the name the engine's
  messages and the docs use. It is `main_with(&[&ManifoldHost])`.
- **Manifold-only parts:** `publish`, `install`, `archive` and the `.mod` packer move with it.
- **Why not dylib plug-ins:** Rust has no stable ABI, so they would be fragile.
- **Why not one binary that picks the host by manifest:** that binary would have to link
  Manifold, which fixed point 3 forbids.

Corpus, fuzz and depth switch to the toy host. Their interp and wasmi paths are already
neutral. The ladder half of corpus moves to Manifold.

## The toy host

The toy host lives at `hosts/toy/` in the core repository. It has five parts.

- **A WIT package**, `toy:host@0.1.0`, with three interfaces:
  - `console.print(msg: string)`;
  - `store.get(key) -> s64` and `store.set(key, v: s64)`;
  - `clock.now() -> s64`.

  Its world `toy-guest` imports those and exports `run(entry: string) -> s64`.
- **A `host.json`.** Its `surface` section declares one declaration kind, `actor`: an item with
  vars, handlers for `on start` and `on tick`, and an implicit receiver `self`. It declares one
  side, `host`, with an effect table. It declares one sync-like modifier, `saved`, which keeps
  a var in the store.

  This exercises every surface mechanism (kinds, modifiers, contexts, triggers) with words
  Manifold doesn't use. That proves they come from the profile and not from leftover
  hard-coding.
- **A prelude `toy.pta`** for the signatures.
- **`patina-toy`,** about 1–2k lines. It implements `HostBackend` with the generic
  canonical-ABI lowering, the core task runtime and in-memory frames, with no persistence. Its
  debug section is `patina.debug`.
- **A runner, in two tiers.** Tier 1 is `patina_interp::Machine` with a toy `Host` impl: fast,
  and it runs every conformance case. Tier 2 is wasm. wasmi runs the core module, as
  `patina-fuzz` already does. wasmtime runs the component in one test crate, which proves the
  component glue end to end.

**Conformance:** `conformance/core/` re-expresses the language-rule decisions (the A, C, F, T
and X families: fails, maps, strings, generics, traits, waits) on the toy prelude. It runs on
both tiers. Today's 114 conformance folders move to Manifold unchanged. They are fixed point
1's regression suite.

## The Bevy host (after the toy host)

`patina-bevy` gives Bevy apps Patina scripts as ECS systems. It has three parts.

- **A host bundle** whose `surface` maps Bevy's vocabulary. A `component` kind lowers to a Bevy
  component that scripts declare. A `system` handler form runs on schedules (`on update`,
  `on startup`). It also declares resources and events.
- **A runtime plugin** (`PatinaPlugin`). It loads components through wasmtime, registers
  script-declared components with reflection, and runs handlers as exclusive systems.
- **A demo,** a small 2D game written in Patina.

Bevy has its own release cadence and heavy dependencies, so `patina-bevy` gets its own
workspace (or repository), outside the core's.

Stage 9 built a smaller first cut than this plan describes: script components on
entities, not components that scripts declare. Its log says why.

**Other hosts (2026-12-07).** The Bevy host left this repository for its own,
[Manifold-Game/patina-bevy](https://github.com/Manifold-Game/patina-bevy), which pins
the core by git rev as patina-manifold does. The owner's call: it is the cleanest
separation. The core keeps one host of its own, the toy host, as its test host and
worked example; every other host, Manifold's and Bevy's included, depends on the core
from outside. The Bevy host is a starter that shows hosting Patina is easy: full Bevy
support is a community venture built on it. The stage log's mentions of `hosts/bevy`
below are history, before the move.

## Paused calls on a generic host (stage 10)

`wait`, `wait first` and `start` are core language: the checker types them, and
lowering makes each function that waits a state machine that pushes its frames and
sets a wake (`patina_ir::suspend`, the core task runtime in `patina_link::tasks`).
What a host adds is where paused calls are kept between runs and when they go on.
Manifold keeps them in its engine (`manifold:core/tasks`). A generic host keeps them
**in the module's own state**, so a data-only host needs no task store of its own.

- **Where they live.** A paused call belongs to the unit whose code started it, on
  the run's handle. It is kept in that unit's state bytes, after its vars: a host
  that keeps instances (`guest.instances`) holds them with the vars it already
  holds, and a host of singletons keeps them in the module's kept region. Saving an
  instance saves its paused calls; loading it into a fresh module resumes them. A
  mod with no code that waits keeps the stage 9 format unchanged.
- **Time is the host's.** The host counts time in ticks of its own and says how many
  make a second (`guest.tasks.rate`: the toy's 10, Bevy's 1,000, milliseconds). The
  module never reads a clock: the host passes `now` when it resumes.
- **One export and one import.** The world exports `resume(now: s64)` (on a host of
  instances, `resume(handle: u64, now: s64)`), which runs, in the order they were
  started, every paused call of the handle that is due: one just started, one
  cancelled, one whose wake has come (`now >= at`) and one that waits on a condition
  (`wait until`, every resume). The world imports `wake(at: s64)` (`wake(handle: u64,
  at: s64)`), which the module calls at the end of a run or a resume whenever the
  handle's earliest wake changed: `-1` when nothing waits, `0` for "at your next
  resume", else the tick. The host keeps that one number per handle (its wake list)
  and calls `resume` when its clock reaches it: nothing is resumed, or even loaded,
  that isn't due.
- **When code runs.** As on Manifold, a started call's first stretch runs in a
  resume, never inside the `run` that started it; a handler or timer whose code waits
  is the core's started function (M2, T5). Calls started during a resume wait for the
  next one. What a resumed stretch raises is heard after the resume, as after a run.
  A waiting timer's hidden task var is let go when its task ends (T5).
- **Ids and cancel.** A task's id is its unit's name hashed into the high half and
  the unit's count of starts into the low half, so ids survive a save and never
  repeat on a handle. `guest.tasks.cancel` names the prelude member that cancels a
  task (`host fn Task.cancel() = "Task.cancel"`); the backend answers it itself.
- **Surviving a change of code.** Each saved frame names its function, site and
  layout (M4). A frame the module has no site for drops its task at load, so a
  call never resumes into code that moved. A change to the unit's vars resets the
  vars (stage 9a) but keeps the paused calls, whose frames are checked on their own.
- **Hosts of singletons save through two exports.** `guest.snapshot` names
  `save-state: func() -> list<u8>` and `load-state: func(state: list<u8>)`: every
  unit's vars and paused calls as one blob, for a host that saves a game.
- **The profile is unchanged.** Waits are the core's, so `surface` declares nothing
  new; everything is in `guest`. A mod that waits on a host with no `guest.tasks` is
  refused at link. So is code that waits for an event, a change or another mod's
  call: those wakes are host-specific (Manifold's `pause-on`, watches and signals),
  and a generic host has no way to raise them yet.

## Verification: the compatibility oracle

Fixed point 1 is checked mechanically, not by inspection. Before any refactor, stage 0 builds a
**differential oracle**. It runs `patina check` and `patina build` on every compilable source:

- `tests/mods`;
- the conformance folders;
- the non-rejected examples;
- the base packs' sources;
- the e2e mods.

For each source it records each diagnostic's code, message and range, and the output
component's hash. The record is captured once with the CLI built at 207b5c6a. After every
stage the new CLI must reproduce it exactly.

Expected differences exist only for files that already fail to parse (recovery anchors). Each
one is listed in the stage log with its reason.

Every stage also passes:

- the patina workspace tests;
- the `split_tests.py --check` layout rule;
- clippy on the touched crates.

Stages that touch lowering or the backend also run `e2e/manifold` against the engine at merged
`next`.

## Stages

Each stage is a series of commits on `exp/agnostic-core` that leaves everything green.

| # | Stage | Done when |
|---|---|---|
| 0 | **Oracle.** Capture tool and baseline at 207b5c6a; prove two captures are identical (no timestamps or paths in outputs). | baseline committed; compare runs clean on `main` |
| 1 | **Host seams.** `HostBackend` trait, with `Db`, the driver's `Host` and the LSP on `dyn HostBackend`. Prelude from the bundle (interp `front`, LSP name). Debug-section option. `HostBundle::from_texts` with optional contract, signatures and brain hooks. Manifold implements it all in place. | oracle zero-diff |
| 2 | **Surface.** `surface` section and `SurfaceProfile`; generic tree nodes; `kind_items()`; legacy `parser.rs` deleted; sema maps words through the profile; Manifold profile data. | oracle zero-diff for valid sources |
| 3 | **Dialect, part 1.** Trait, words and code registry, message templates. The whole-module passes (blocks, brains, predict, client, editor, ranges, screen_values, permissions, the hooks' brain half) move behind `mod_bodies` into `patina-manifold`. Core effect-summary engine. | oracle zero-diff |
| 4 | **Dialect, part 2.** `resolve` and host forms, kinds and implicit names, `enter_body`/`finish_body`; `Cx` game flags become plug-in state; handler forms from the profile. | oracle zero-diff; sema names no game word (guard test) |
| 5 | **Types and IR.** `Ty::Host`, host layouts, THIR `Node::Host`, IR `Names` hooks, `HostOp`, host sides. | oracle zero-diff; e2e/manifold green |
| 6 | **Generic backend.** Codec, wire, start and link tail into core; generic canonical-ABI lowering from WIT. | oracle zero-diff; lowering unit tests |
| 7 | **Toy host.** `hosts/toy`, `patina-toy`, two-tier runner, `conformance/core`, `patina-cli::main_with`. | toy conformance green on both tiers |
| 8 | **The cut.** Manifold layer into `patina-manifold` (git-rev pin on core, `[patch]` for co-development). | `cargo tree -i patina-manifold` empty in core; full Manifold suite green against the pin |
| 9 | **Bevy host.** `patina-bevy`, plugin and demo. | demo runs headless in a test |

Two guard tests land with the stages that make them true:

- **Stage 4:** no Manifold game word appears in core crates' code (sema, syntax, ir, wasm).
  It works like the engine's layer guard, with an exact allowlist that only shrinks.
- **Stage 8:** no core crate depends on `patina-manifold` by any route.

## Core words and host words (added 2026-12-06, before stage 4)

Host-declared words are unusual. Most engines extend a fixed language with annotations,
because they don't own the language. That makes word ownership a rule to settle now, while
Manifold is the only host. Three questions need answers: which words the core may grow into,
what happens when two sources declare one word, and how the core adds a keyword without
breaking anyone's code.

1. **Two lists the core owns.**
   - *Core keywords:* the parser's `is_reserved` list, plus the words the core recognises by
     position (`every`, `struct`, `enum`, `trait`, `with`, `upgrade`, `was`, `acts`, `host`
     and the others stages 2–4 leave in core).
   - *Future words:* a short list the core may want later, such as `async`, `await`, `yield`,
     `const`, `static`, `type`, `impl`, `where`, `loop`, `macro`, `use`, `as` and `dyn`.
     Stage 4 fixes the exact list from the grammar's plans.

   A host profile may declare **no word on either list**. Loading a profile that does is an
   error that names the word and the list.
2. **Reserving a word is about profiles, not user names.** A future word stays a legal
   identifier in scripts until the core actually takes it. Listing it only stops hosts from
   claiming it, so the list costs existing code nothing.
3. **The core takes a new keyword only in a new edition.** A manifest's `edition` key (default:
   the edition the project was made with) decides whether a future word is a keyword. Old
   projects keep compiling forever, and moving up an edition comes with a mechanical rewrite
   (`patina fix --edition`).
4. **Merging profiles.** A host may build its profile from several sources, for example
   Bevy plug-ins that each declare words. Identical declarations of one word merge. Different
   declarations are a load error that names both sources. No word is silently shadowed.
5. **Tooling outside the language server.** Words are recognised by shape (stage 2), so a
   generic editor grammar can highlight host words in their positions without knowing the
   host.

## Risks

- **Stack budget.** Hooks in `expr` and `name` would cost stack frames. Keep calls at leaves
  and mark them `#[inline(never)]`. `patina-manifold/tests/review_depth.rs` guards it.
- **Incremental correctness.** Plug-in data must enter every shape hash it can change.
- **Diagnostics in broken files.** Recovery-path messages can change. The oracle lists every
  such change; conformance `mistakes/` fixtures that assert them are regenerated and reviewed,
  not loosened.
- **Size.** Stages 3–5 touch ~25k lines. Each stage keeps the oracle green, so a stopped stage
  leaves a working compiler.

## Stage log

*(Each stage appends: what was built, the oracle result, the tests run, and any listed
difference.)*

### Stage 0: the oracle (2026-12-06)

**Built.** `tools/oracle/` ([README](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/tools/oracle/README.md)): `oracle.py capture
--patina <exe> --out <file>`, `compare <baseline> <new>` (differences by case; exit 1 on
any) and `list`. It drives the `patina` CLI, `check` then `build`, over 261 cases at 12
jobs in about 4.5 minutes:

- `mods/*`: the 42 `tests/mods` mods, data packs included;
- `base/*`: the 6 base packs with scripts, copied out of the base checkout;
- `e2e/*`: 5 mods e2e builds from files (`e2e/browser/overflow/patina-overflow`, the three
  `kept_unloaded` mods, the auction with `auction_load_bench.pta`);
- `conformance/*` and `examples/scripts/*`: 208 cases. These are each folder written out
  as the mods the ladder makes of it: whole mods, alternatives built apart, and every
  mistake in place of what it stands for.

Each case is built with its dependencies passed as `--with`.

The CLI has no machine-readable output, so diagnostics are read from its text: code,
severity, message, file, line, column, caret width, source line, notes, help and fixes.
Every file a run writes is hashed. `check` writes none; `build` writes the component,
`contract.toml` and the text catalogue.

**Design calls the next stages need:**

- The oracle drives the CLI's command line, never the compiler's crates, so it survives
  every refactor up to stage 8's `main_with`. The Manifold `patina` binary must keep
  `check`/`build <folder> --engine <checkout> --with <folder>...` and the text format of
  diagnostics, or the oracle's reader (`runner.py`) changes with it.
- Conformance and example folders are not mod folders. `corpus.py` writes them out
  following the ladder, with two documented differences:
  - every folder depends on every base pack;
  - each mod asks for every permission node, a fixed list, because the ladder reads no
    `mod.toml`.

  `compare/` scripts, decision fragments and sources e2e assembles in Rust are not
  covered.

**Normalised, and nothing else:**

- the capture's work folder (`$WORK`) and the engine checkout (`$ENGINE`), as absolute
  paths in any line;
- the milliseconds of `read in N ms` and `built <id> in N ms`.

**Determinism.** Two pairs of captures with the same binary were each identical. The
second pair was the baseline and a repeat in another work folder: `compare` reported "no difference in
261 cases". A tampered record shows each kind of difference: exit code, diagnostic text
and column, output hash, and a missing or new case.

**Baseline.** `tools/oracle/baseline-207b5c6a.json` (809 KB, committed). It was
captured with `E:/manifold-worktrees/patina-oracle/patina-207b5c6a.exe`, built with
`cargo build --release -p patina` at f0557918 (207b5c6a plus documentation only):

- sha256 of the binary: `487875d45c8c4ce9c1ce17b9ba5c397e090f4d37a4dcc0414d2c86fef969a07d`;
- engine: `hit-region` at 71884f387c05;
- base: `base-combined-r2` at 6d9a7c553e77.

What the baseline holds:

- 196 cases check and build clean. 65 have errors, which is their recorded behaviour:
  - 64 are corpus cases, most of them mistakes;
  - 1 is `mods/patina-quests`: `P0615 there is no item base:bread` against this base
    checkout.
- 109 diagnostics from `check`, and 492 files written by `build`.

Compare against the same engine and base commits. `compare` treats a different engine
or base commit as a difference.

**Tests, pre-existing state.** Command:

```sh
PATINA_MANIFOLD_ENGINE=E:/manifold-worktrees/hit-region \
PATINA_MANIFOLD_BASE=E:/manifold-worktrees/base-combined-r2 \
RUSTUP_TOOLCHAIN=1.96.1-x86_64-pc-windows-msvc CARGO_BUILD_JOBS=12 \
desk-lease --small --est 25m --label agn-s0 -- bellows local cargo test --workspace --no-fail-fast
```

Node v24 was present, so the corpus export test ran. Result:

- 362 test binaries;
- 2470 passed, 0 failed, 3 ignored;
- the ignored tests are `#[ignore]` by design: `release_the_base_packs_that_hold_code`
  (a tool), `questbook_costs` and `format_costs` (measurements).

**The list of tests already failing is empty.** Later stages may not add to it.

`split_tests.py --check .` is clean.

`e2e/manifold` was not run. Its command, from `e2e/manifold/README.md`:

```sh
cd e2e/manifold
MANIFOLD_HOME=<a fresh temp folder> CARGO_BUILD_JOBS=12 CARGO_TARGET_DIR=<a target folder outside the checkout> cargo test -- --nocapture
```

It needs the engine linked at `e2e/manifold/engine` (`tools/link-engine.ps1`) and
`PATINA_MANIFOLD_BASE`.

**Commits:** `oracle: a compatibility oracle for the agnostic-core split, and its baseline
at 207b5c6a`; `proposal: stage 0 log`.

### Stage 1: host seams (2026-12-06)

**Built.**

- **`patina-backend`, a new crate** below `patina-db`: the `HostBackend` trait, `BodyRef`,
  `LinkInput`/`Linked`, `SavedPart`/`PartKinds`, `DataFiles`/`Written`, `PreludeSource`,
  `HostMemory`, and the shape ledger (`ledger`, moved from `patina-manifold::package`).
  It depends on host, sema, ir and syntax only. It is not in `patina-db`, as the proposal
  sketched, because db's own tests use `patina-manifold`: Manifold depending on db would
  be a dev-dependency cycle, which duplicates db's types. It is not in `patina-host`,
  which is data only and can't name sema or ir types.
- **`Db` holds `Arc<dyn HostBackend>`.** `patina-db`'s `src` names no `patina_manifold`,
  and `patina-manifold` is a dev-dependency only. The proposal's `prepare` became the
  hooks the code actually needed:
  - `saved_parts` and `part_kinds`: persist versioning, with the ledger's legacy rule as
    `KindlessRow`;
  - `check_screens`, with `HostMemory` kept across builds for the both-ways check;
  - `fill_names`: kept assets, watch parts, text form;
  - `calls_in_read`, `held_without_asking` and `block_state_node`;
  - `record_release`, for a host's ledger marks;
  - `data_files`, for the language server;
  - `link`.
- **Manifold implements it in place** (`host_backend.rs`).
  - It reads what it carries from earlier releases (the player frame, niche carries)
    from `LinkInput::ledger` itself, so `LinkInput` lost those two fields.
  - Its declarations, `contract.toml`, `[[extends]]` and `player_frame` are `Packaged`
    in `Linked::host`, reached by `ManifoldLinked::manifold()`.
- **The reload check (still in db)** takes saved parts as data.
  - A part's id rule is documented in core: the holder's snake key, then `--name`.
    `belongs_to` applies it.
  - A ledger row whose id starts with `-` is a host's mark (`ledger::is_mark`).
- **Generic helpers move into core:** the custom-section helpers to
  `patina_wasm::sections`, and atomic writes to the CLI's `disk`.
- **The prelude comes from the host.** `patina_interp::front::Front::new(prelude_text)`;
  the interpreter `include_str!`s no prelude. The language server's `Mods::prelude`
  returns a `PreludeSource`, so the file it keeps is named by the host, and `patina-lsp`
  no longer depends on `patina-manifold`.
- **Debug section.** `patina_wasm::AssembleOptions { producer, debug_section }`; patina-wasm
  names no default host. Manifold passes `manifold.debug`.
- **Bundles from text.** `HostBundle::from_texts(host_json, contract?, signatures?, wit)`.
  - An absent part is empty, and the digest hashes only the parts given, so Manifold's
    digest is unchanged.
  - Brain hooks were already optional in the description.
  - Manifold's `Backend::new` refuses a bundle without any of the three.

**Commits.**

- 3d863e93 `wasm: the debug section's name is the host's (AssembleOptions.debug_section)`
- a230bad5 `host: a bundle's contract and signature list are optional; Manifold requires them`
- 73fc496d `interp: the front end takes its host prelude from the caller (Front)`
- 0ddee9f6 `backend: the database, the command line and the language server reach the host through HostBackend`
- 3ba2b672 `decisions: the persist-version proof is the ledger's test, now in patina-backend`

**Oracle.** `oracle.py compare tools/oracle/baseline-207b5c6a.json` against a capture with
`cargo build --release -p patina` at 3ba2b672: "no difference in 261 cases". The engine
and base checkouts were the baseline's. The binary's sha256 was
`804d439d555a9bde2d60b3cb1576fb59a1f5f9ca4d8afe86aa6aa81feb86614a`.

**Tests.**

- `cargo test --workspace --no-fail-fast`: 2474 passed, 0 failed, 3 ignored. Stage 0
  had 2470. The 4 new tests are the three in `patina-host/tests/bundle_texts.rs` and
  Manifold's `kindless` rule test. The moved ledger, section and atomic-write tests
  keep their counts.
- `cargo clippy --workspace --all-targets -D warnings`: clean. `cargo fmt --all`:
  clean. `split_tests --check`: clean.
- The last test run had `CARGO_PROFILE_{DEV,TEST}_DEBUG=0` and `CARGO_INCREMENTAL=0`,
  because the E: Dev Drive was full: links failed with "not enough space" at default
  settings.

**Bridges left (each marked `// bridge(stage 7)`).**

- The CLI driver still reads a mod folder as Manifold lays it out (data, brains, blocks,
  screens, models, `uses`, `[[extends]]`, `contract.toml`). It makes its backend from
  an engine checkout, and reaches `Backend` through `Backend::of(&dyn HostBackend)`.
- The corpus ladder, fuzz stages and the web build make Manifold's backend. The fuzz
  stages already hold it as `Arc<dyn HostBackend>`.
- The ir and fuzz tests build their `Front` from Manifold's prelude.

**Deferred, and why.**

- Amounts and brains in `build_all` are sema calls with Manifold words. They move with
  the Dialect (stages 3–4), not behind a backend hook now.
- `LinkInput` still carries some fields only Manifold reads (`uses`, `manifest`,
  `realm_listed`, `memory_types`, `data_texts`, `data`). They are data, not Manifold
  types; stage 6 trims them with the generic backend.
- `Linked` keeps `data_files`, with the host's own part in `host`. The proposal's
  `files`/`sections` shape waits for stage 7's `HostFactory`, which decides who writes
  `contract.toml`.

**Design calls for the next stages.**

- `HostBackend` is dyn-compatible and `Send + Sync`. `as_any` is a permanent hook for a
  host's own tools; `Backend::of` downcasts.
- Hooks default to "a host that saves nothing, has no screens and needs no names".
  Only `id`, `bundle`, `prelude`, `prelude_source`, `debug_section`, `as_any` and
  `link` are required: what the toy host (stage 7) needs.
- The reload check compares only components' parts, as before (`is_component()`). An
  item's saved parts are versioned in the ledger but not reload-checked.

### Stage 2: the surface (2026-12-06)

**Built.**

- **The parser is word-agnostic.** `KindItem`, `Modifier`, `ContextBlock`,
  `TriggerFamily`, `TriggerOption` and `VarClause` replace the kind-specific nodes;
  `SourceFile::kind_items()` is the one view. A run of non-reserved words before an item
  decides it by the token after the run: `{` or `:` a body, `for` a `for` declaration,
  `in` a folder, a line's end a bare one, and the run's words before the last are
  modifiers. `struct`, `enum` and `trait` end a run, so `unique struct` stays a struct. A
  member's modifiers are the words before its member keyword. A context block is a
  non-reserved word followed by `{` as a statement. `on word name` is a trigger family
  (after `every`, A1), `, word: value` after a timer is a trigger option, and `word .case`
  after a var's value is a var clause. `component`, `sync` and `predicted` left the
  parser's reserved words and recovery anchors; the core lexer and parser name no game
  word outside tests.
- **The recogniser is gone.** `parser.rs` and `lexer.rs` are deleted, with the gap report
  that used them (`docs/gap-report.md`, `patina-corpus`'s default mode: the tool now needs
  `--ladder` or `--proofs`). The fuzz stages and their regression tests use the tree
  parser.
- **The profile is data.** `SurfaceProfile` (`patina-host`) is read from host.json's
  `surface`; Manifold ships it as `crates/patina-manifold/prelude/surface.json` and adds
  it to a bundle without one. host.json's `kinds` reads as `types`.
- **Sema reads words through the profile.** `HostPrelude.surface` carries it from the
  backend; `Words` (`patina-sema/src/surface.rs`) answers a declaration's class, a
  modifier's class, a context's side, a family, an option and a clause.
  `surface::check` says what doesn't fit, as P0101: a word the profile doesn't declare
  ("expected an item such as `component`, found `widget`"), a declaration in another
  shape than its kind's, a modifier where it may not stand or with the wrong argument, an
  unknown context, family, option or clause, and a name the profile reserves (today's
  message). Every other message names the host's word. `runs.rs` reads the declarations
  whose members run code, and `runs::members_of` replaces the two copies of the
  holder-to-members match in db and the interpreter.
- **The language server** reads the words too: semantic tokens colour each host word
  `keyword`, by where it stands and, with a check, only if the profile declares it;
  completion and hover say an item's kind with its profile word; rename refuses a name the
  profile reserves. It has no keyword completion and no outline to port.
- **The guard.** `patina-syntax/tests/corpus_lossless.rs` parses every source of
  `examples/`, `conformance/` and `tests/mods/` but rejected fragments: each tree's text
  is its file's, every script that is no mistake and no fragment parses with no error,
  and every host-word node holds its word.

**Commits.**

- 08185cfe ``host: a surface profile in host.json, and `kinds` reads as `types` ``
- adb6669d `syntax: a word-agnostic tree; sema reads the host's words through its surface profile`
- 9822ebfb `lsp: the host's words are keyword tokens, by where they stand and what the profile declares`
- 573e8fd1 `syntax: every corpus source round-trips through the generic tree (the stage-2 guard)`

**Oracle.** `oracle.py compare tools/oracle/baseline-207b5c6a.json` against a capture with
`cargo build --release -p patina` at 573e8fd1: "no difference in 261 cases", against the
baseline's engine and base checkouts. The binary's sha256 was
`1df610c622d6d3a7381cb4ddf36cb0368a797a4348acb89315b4068a96e25975`. No source changed
how it parses or checks, so there is no list of differences.

**Tests.**

- `cargo test --workspace --no-fail-fast`: 2479 passed, 0 failed, 3 ignored (stage 1:
  2474). New: three surface-profile tests and two bundle tests in `patina-host`, the
  corpus guard, and the host-word tokens test; gone: two `lib_test` tests of the
  recogniser.
- No mistake fixture changed. Parser tests that read kind-specific nodes read the generic
  ones. Five expectations changed, each because a word is now read by its shape:
  - `format_rules`: `widget Scatter { }` is a declaration by its shape now and formats;
    the malformed input is `struct { }`.
  - `review_lines`: the first-line error's source is `42 Counter {` (a misspelt
    `compnent` is a declaration by its shape, refused by the checker).
  - `gaps_parser`: `fn f(sum amount: int)` reads `sum` as the parameter's label (A2); the
    checker refuses it there (P0496), as before.
  - `proofs_b_syntax`: `loop { }` is a context block by its shape; the checker refuses the
    word, which no host lists. `repeat 3 {` still doesn't parse.
  - `blocks_syntax`: a modifier before `block` is a `Modifier` node; `pub` is not one.
- `docs/reference/errors/README.md` regenerated: P0930, P0931 and P0945 are raised in
  `runs.rs`.
- clippy `--workspace --all-targets -D warnings`, `cargo fmt --all`, `split_tests --check`
  and `git diff --check`: clean.

**Bridges left (each marked `// bridge(stage 4)`).**

- `Holder` keeps its Manifold variants; `surface::holder_of` and `class_of_holder` map
  classes to them.
- The interface's text scanners (`block_head`, `internal_fns`, `marked`,
  `predictable_mark`) read a generated surface in Manifold's words.
- The language server's var signature spells `Audience` arguments (`owner`, `viewers`,
  `team`).

**Deferred, and why.**

- The profile's `types` (handles, clock, units) are read and typed but not consumed:
  `Ty::builtin` and the lexer's units stay core until stage 3 (types) decides them.
- Implicit receivers (`block`, `item` named in code) and `thir`'s server statement stay as
  they are; they belong to the checker's Dialect (stages 3–4).

**Design calls for the next stages.**

- Host-word errors are P0101 from sema, not parser errors: the parser can't know a word
  is wrong.
- A2 is positional in the tree: `Modifier` nodes stand only in an enum case's values; a
  parameter's leading word is its label, and sema decides.
- `pub` is core visibility, not a profile modifier.
- `HostPrelude.surface` joins the host's shape key, so a profile change rebuilds every
  mod.

### Stage 3: Dialect, part 1 (2026-12-06)

**Built.**

- **The trait.** `patina_sema::dialect::Dialect` (`dialect/mod.rs`, `dialect/api.rs`):
  `profile`, `new_memory`, `item`, `mod_signatures`, `enter_body`, `resolve`, `effect`,
  `finish_body`, `made_bodies`, `mod_bodies` and `surface_marks`, each with a default that
  does nothing. A hook sees narrow views, never `Cx`: `ItemApi`, `ModSigs` (the units, the
  prelude, the assets, the dependencies' functions, and the dialect's memory between
  builds), `BodyApi` (the typed body and a `report`), `MadeIn`, `ModBodies` (every body,
  the texts, the scripts data files name, the manifest, `uses`, amounts) and `Summaries`
  (access and purity). `ModOutputs` hands back diagnostics, diagnostics said after the
  backend's check of the other files, effect sites and predictable functions.
  `DataOnlyDialect` is the default: a host with no rules of its own is complete. The
  dialect reaches the checker as `HostBackend::dialect()` (`Db`) or as `Front::new`'s third
  argument (the interpreter's front end); `CheckCx` carries it.
- **Called today:** `mod_signatures` (db and front), `finish_body` (at the end of
  `check_body`, from an `#[inline(never)]` leaf, so the descent pays no stack),
  `made_bodies` and `mod_bodies` (db; the front makes bodies too). `item`, `enter_body`,
  `resolve`, `effect` and `surface_marks` have no call site yet (their docs say so): they
  are stage 4's.
- **Manifold's dialect** (`patina-manifold/src/dialect/`, `ManifoldDialect`) holds what
  moved out of sema, each diagnostic verbatim: predicted code (`predict.rs`), client code,
  editor code (`editor.rs`: the body rules, gizmo targets, brushes), request values
  (`screen_values.rs`), block ranges (`ranges.rs`, at `finish_body`), the brain half of
  hooks (`hooks.rs`), brain files against components (`brains.rs`, `brain_getters.rs`,
  and `brain_names.rs`, db's former `brain_names` memory), block world checks
  (`blocks.rs`), data-file scripts (`scripts.rs`, from `data::check_scripts`), platform
  permissions (`permissions.rs`) and mint grants (`mint_grants.rs`, from db). Its moved
  unit tests are in `patina-manifold/tests/src/dialect/`. `held_without_asking` and
  `block_state_node` left `HostBackend`; `BodyRef` moved from patina-backend to sema.
- **What stays core.** `purity.rs` (the core half of hooks: what computes only, closed
  over calls, and a struct's functions, P0491), `effects::lines`, access, the
  amounts db collects (host-neutral: `KindClass::Conserved`), and the brain data types and
  per-item block rules in `brains.rs`, `blocks.rs` and `editor.rs`, which the item pass
  reads (`// bridge(stage 4)`). `DepFn` and `surface_fns` moved to `interface.rs`, `snake`
  to `items.rs`. Shared messages (P0201, P0501 to P0503, P0506) are made once in
  `diag::common`.
- **The summary engine.** `summary.rs`: `Lattice` and `summarize`, and `summarize_by` for
  a fold that needs context. Gauss-Seidel: functions in the order given, calls in order,
  folded in place, round after round until a round changes nothing, so a first-wins summary
  is deterministic. Ported, with identical results: `mark_waits`, access's closure, purity's
  closures, and predicted code's closure (in key order, callee absent is no change).
- **The code registry.** `CORE_CODES` (generated, `dialect/core_codes.in`: 339 codes);
  `HostProfile.codes` (Manifold's 52, each with its index title, `codes.in`) and
  `HostProfile.borrows` (the core's codes a host's rules raise too: Manifold's P0491,
  P0601, P0602, P0854, P0945). `check_codes` holds a host to it, asserted in debug builds
  in `Db::new` and `Front::new`; `reference.rs::each_code_has_one_owner` keeps all three
  lists exact against the sources and the index.
- **Words.** `Words::noun(role)` gives the profile's `words` entry, else the core's
  neutral noun (`surface::NOUNS`: `holder` unit, `holders` units, `carrier` entity), and
  `surface::a` its article. P0210's messages read them; Manifold's `surface.json` fills the
  three roles, so its text is unchanged.

**Commits.**

- 4cdc1169 `sema: a Dialect trait and a summary engine; Manifold's whole-mod passes move to patina-manifold`
- ffef935a `sema: a code registry: the core's codes, a host's own, and the core's it borrows`
- 45b60763 `sema: core messages name a host's things by role; P0210 reads Manifold's words`
- this entry, with the dialect doc example's `borrows`

**Oracle.** `oracle.py compare tools/oracle/baseline-207b5c6a.json`: "no difference in 261
cases" at 4cdc1169 and at 45b60763 (binary sha256 `b7bdf917131a877af337ab263e4489cb6e2c7467aa8f7cf3ebf94d764da2274b`), against the baseline's engine
and base checkouts. Diagnostic order held without a change: dialect diagnostics are said
before purity's struct diagnostics (the old `hooks::check` order), db's stable sort by file
and place does the rest, and `after_files` keeps permissions and mint grants after
`check_screens`.

**Tests.**

- `cargo test --workspace --no-fail-fast`: 2489 passed, 0 failed, 3 ignored (stage 2: 2479). Moved, not lost: the
  two permissions unit tests and `review_depth.rs` (17 tests, now
  `patina-manifold/tests/review_depth.rs`, running the checker with Manifold's dialect and
  the predicted pass) went from patina-sema to patina-manifold. New: three summary-engine
  tests, two `check_codes` tests, two noun tests, `each_code_has_one_owner`, and the two
  doc examples (`dialect`, `summary`).
- `docs/reference/errors/README.md` regenerated: the moved codes are raised in
  patina-manifold's files.
- clippy `--workspace --all-targets -D warnings`, `cargo fmt --all`, `split_tests --check`
  and `git diff --check`: clean.

**Size.** patina-sema `src`: 53,213 lines before, 48,237 after (−4,976).
patina-manifold `src`: 61,211 before, 67,759 after (+6,548; the difference beyond the move
is the dialect's glue and the docs of the trait's views, which are sema's). No new file
passes 1,000 lines but `dialect/predict.rs` (1,425), which moved from sema (1,474; its
closure is now the engine's).

**Deferred, and why.**

- `item`, `enter_body`, `resolve`, `effect`, `surface_marks`: no call sites. They replace
  `Cx`'s game flags, implicit names and the interface's text marks, which are stage 4's.
  `ModOutputs.predictable` carries the predictable functions to the interface until
  `surface_marks` does (`// bridge(stage 4)`).
- Loops left on their own fixpoints: client code's (round-based, Jacobi order, keeps the
  shortest chain for its message: Gauss-Seidel would change which chain a message names),
  screen values' (a taint walk that reads callers' and callees' kept values mid-walk, not a
  per-function summary), and `held_calls` (a syntactic name flow over the mod's shared held
  vars). Porting any of them changes results.
- The "engine's" qualifier of a host type a mod shadows (`diag::engines`, `as_code`,
  `prelude.rs`) is a host word in core messages; it needs the phrase table's markup, not a
  noun, and waits for stage 4's host forms. P0210's `what` (`a block type`) names a
  `Holder` variant, which stage 4 replaces.
- The profile's type section (units and handles through `Ty::builtin`): not started; stage 4
  or 5, with `Ty::Host`.
- P0601 and P0602 mean different things in Manifold's screens than in the core's asset
  names; renumbering changes the oracle's output, so they are borrowed for now.

**Design calls for the next stages.**

- A host's rules raise a core code only by borrowing it (`HostProfile.borrows`); the code
  list files are `.in` includes so the index's source scan finds where a code is raised,
  not the list.
- The dialect's memory (`DialectMemory`) is the db's per-mod store across builds, as
  `HostMemory` is the backend's.
- A pass that needs a whole-mod view gets it from `ModBodies`; a pass that needs the body
  being checked waits for `BodyApi` (stage 4), never `Cx`.

### Stage 4a: declaration kinds, handler forms and word ownership (2026-12-06)

**Built.**

- **Word ownership.** `patina_syntax::words` holds the core's three lists: `KEYWORDS`
  (the parser's 21 reserved words; `is_reserved` reads it), `POSITIONAL` (33 words the
  grammar or the checker reads by position: `every`, `start`, `struct`, `with`, `host`,
  `as`, `type`, `where` and the rest) and `FUTURE` (`const`, `dyn`, `impl`, `macro`,
  `static`, `yield`). The future list leaves out what the decisions settled against:
  `async` and `await` (a wait is `wait`, and no function is marked), `loop` (M8: `while`
  and `for` only) and `use` (imports are `import`; `use` is Manifold's event). `type`,
  `where` and `as` are already the core's by position. `SurfaceProfile` refuses at load a
  profile that declares a word on any list, naming the word, its table and the list
  (`patina_host::words::declared_core_words`); a side's key is exempt, since no script
  writes it. `patina_host::words::merge` builds one profile from named sources: identical
  declarations merge, different ones fail naming both sources, reserved words are the
  union, and the result is validated as one profile. The proposal's toy context `host`
  (a positional word) is `hosted` in the tests.
- **Kinds.** `Holder::Kind(KindId)` replaces `Component`, `Block`, `Item`, `Brush` and
  `Gizmo` (`Struct`, `Extend` and `Free` stay). A `KindId` (`patina_sema::kinds`) is a
  kind word's place in the profile with its class; `UnitSig::is(class)`, `class()`,
  `kind()`, `is_attached()`, `on_editor()` and `runs()` ask it. `ComponentSig` is
  `UnitSig`; `gizmo_for` is `for_type`; `side` is the kind's declared side (`"side":
  "editor"`), or Local under the `client` modifier.
- **Kind data.** `UnitSig.ext: UnitExt` holds a host's typed data per unit (a
  `KindData` value of each type: `Clone + PartialEq + Debug`, and a `shape` that feeds the
  incremental build). `block` and `item` left `UnitSig`: Manifold's dialect stores
  `BlockSig` and `ItemSig` there. `FileItems::shape()` and db's `shape::component` hash
  it; `kinds_test.rs` shows a change of kind data changes the shape, and that the same
  data gives the same shape again.
- **The item hook is called.** `Dialect::item(cx, step) -> bool` runs at each step of the
  core's reading of a kind's declaration (`ItemStep`): `Head` (a definition file joined, a
  trait claimed, editor marks; `false` drops it), `Member` (`false` refuses it), `Var`,
  `Handler` (with `HandlerHead`: the event, a request's name and the form; `false`
  refuses it), `Timer`, `Heard` (a handler of a host event, read) and `Done`. Steps keep the
  old order of every diagnostic, which one call per declaration could not.
  `ManifoldDialect` implements it in `dialect/declarations.rs`: a block's definition
  (sema's `blocks::block_sig`, P0452 to P0454), `var` (P0455) and upgrade (P0457), items (`Carried`, P0872 to P0881, merge rules), editor
  code (P0930, P0931, P0940 to P0942, P0945), a request to a block or an item (P0458),
  block `on tick`/`on start` (P0475), client code's events (P0516, P0517, P0852, and
  sema's P0853), timers (P0451, block timer forms), `entity.motion.ended` (P0839), Local
  actions (sema's P0514), and a unit's `catch_up`, `use` and states (sema's `blocks`
  checks, called from `Done`). `ItemCx` carries the dialect.
- **Handler forms from the profile.** A kind's events and forms are its profile entry's
  `hears`: `only` (a brush's `stroke`), `prefix` (`Block.`, `Item.`), `also` (an item's
  `press`), `forms` (the component's `tick`). `handler_forms` declares a host's forms
  (`tick`: `every_tick`); a rollback modifier lists the events it may stand on
  (`predicted`: `press`, `release`, `entity.motion.ended`). The core keeps `on every` and
  `on start`, whose words are its own (`start` is positional, so no host may declare it).
  A data-only host gets the core's generic P0101 for a kind or form mismatch; Manifold's
  hook answers first with its own codes.
- **Sites asking a kind.** The `is_block`/`is_item`/`is_brush`/`is_gizmo`/`is_editor`
  calls in staying code now ask the class (72 sites, `bridge(stage 4b)` where the rule is
  Manifold's: the checker's block, item and editor rules wait for `resolve` and
  `enter_body`). `patina_manifold::kinds::ManifoldKinds` keeps the names for Manifold's
  own code. The LSP reads `hears.only` for editor events and `KindId::word` for a kind's
  word.
- **Predicted code's pass** is three modules (`dialect/predict/`: `mod.rs` 162 lines,
  `walk.rs` 602, `summaries.rs` 261, `handlers.rs` 482).

**Commits.**

- 9e43ab4e `host: who owns a word: the core's keyword, positional and future lists, checked when a profile loads; profiles merge from sources`
- 82f4fd0c `manifold: predicted code's pass in three modules: the walk, the function summaries and the handlers' check`
- 3f551625 `host: a kind's side and the events it hears, a host's handler forms, and the events a rollback modifier stands on, in the surface profile`
- 65e254cd `sema: a unit is of a host kind (`Holder::Kind`), keeps the host's kind data, and the host's dialect reads each step of a declaration; Manifold's kind rules move to its dialect`
- this entry

**Oracle.** `oracle.py compare tools/oracle/baseline-207b5c6a.json`: "no difference in 261
cases" (binary sha256 `854edd08387a79f6088652e4fc6eb598f63b59ab4fc4bc413dcbb82d947c226c`,
the tree of 65e254cd before `cargo fmt` and the host test), against the baseline's engine
and base checkouts. The steps of the item hook keep each diagnostic where the old code said
it; db's stable sort by file and place does the rest.

**Tests.**

- `cargo test --workspace --no-fail-fast`: 2503 passed, 0 failed, 3 ignored (stage 3:
  2489). Moved, not lost: `a_block_is_typed_from_its_definition` and
  `a_components_timer_runs_exactly` went from `patina-sema/tests/check.rs` to
  `patina-manifold/tests/declarations.rs` with their rules (the decisions' proof comment
  names the new place). New: the core's word lists and profile merging (syntax and host
  `words_test.rs`), a kind's side, hears and forms (host `surface_test.rs`), `KindId` and
  kind data in the shape (sema `kinds_test.rs`, four), and Manifold's declaration rules
  (`declarations.rs`, three more).
- `docs/reference/errors/README.md` regenerated; `core_codes.in` lost the 21 moved codes,
  Manifold's `codes.in` gained them (73), and `borrowed.in` is P0406, P0475, P0491, P0601,
  P0602, P0854 (P0945 is now Manifold's own).
- clippy `--workspace --all-targets -D warnings`, `cargo fmt --all`, `split_tests --check`
  and `git diff --check`: clean.

**Size.** patina-sema `src`: 48,238 lines before, 48,126 after (−112: the
moved rules, less `kinds.rs` and the step views). No new file passes
1,000 lines (`declarations.rs` 726).

**Deferred, and why.**

- Mod-wide block rules (`blocks::needs_on_blocks`, the block-event sync P0406,
  `settings_changed`'s P0501) stay in core, asking the class; they read `Cx`-free
  signatures but are Manifold's, and go with `BlockSig`, `ItemSig` and their readers in
  `check.rs` (`block.stage`, `ThisBlock`) to 4b's `resolve` and `enter_body`.
- The editor sandbox lists (`editor.rs`: brush and gizmo targets) and `may_call` stay in
  core, keyed by class, for the checker's P0946 to P0948 and the LSP; 4b's `resolve`.
- Messages that name Manifold's kinds or events (`predicted_on_wrong_event`'s
  "`on press`, `on release`", `client_hears`, `local_action`, "a block type") stay; the
  phrase markup is 4b's.
- A nameless or untargeted editor declaration (a parse error already) no longer reaches the
  hook, so P0930 isn't said beside the parse error.

**Design calls for the next stages.**

- The item hook is stepwise, not one call: a host's rule lands where the old one stood, so
  diagnostics keep their order and a hook claims a trait (`Carried`) before the core looks
  it up.
- `KindId` carries its class: a core rule asks the class, never the word.
- Kind data is a typed any-map on the unit; a host type in it implements `KindData`, and
  what it declares must reach `shape`.
- Editions: the `edition` key would be read where `Db::set_manifest` takes the mod's
  `mod.toml` (patina-db `lib.rs`), and passed to `patina_syntax::parse_file` (part of the
  parse cache's key) for `grammar::is_reserved`, which would take the edition's keywords:
  `KEYWORDS` plus the `FUTURE` words that edition takes.

### Stage 4b: host phrases, host forms, implicit names and the game-word guard (2026-12-06)

This stage did items 2 (part), 5 and 6 of its brief. Items 1, 3 and 4, and the rest of
item 2, are left for a stage 4c (listed under **Deferred**).

**Built.**

- **Host phrases (item 5).** Core messages take the host's words from the profile's
  `words` table (`patina_sema::surface::NOUNS` lists each role and what it is for):
  the host's name for itself (`host`, `host's`), its sides (`authority`, `local code`,
  `local machine(s)`), and the phrases of P0514 (`local action`), P0853 (`local hears`)
  and P0830 (`rollback others`; the modifier and its events come from the rollback
  modifier's entry). A type the host names is marked with private-use characters
  (`diag::host_named`) and spelt by `Names::host_named`, so "the engine's `Aim`" and
  "a block type" (P0406) read the profile; a data-only host says "the host's". The three
  messages left `items.rs` for `diag::common`, called by Manifold's declaration hook.
  Manifold's text is byte-identical.
- **Host forms (item 2).** `SurfaceProfile::host_forms` lists the host members whose
  calls the host checks itself (Manifold: `guest:spawn`, `guest:client.request`,
  `guest:loot.roll`, `guest:analytics.emit`, `guest:screen.open*`). The checker asks
  `Dialect::resolve(Query::HostForm(HostFormCall))` for each; a dialect answers every
  form it lists (`None` gives an expression of no type, unreported). `BodyApi`
  (`dialect/body.rs`) is the hooks' view of the checker: a `BodyChecker` trait the
  checker implements (check an expression, read and fit arguments, read and build a
  host call, `must_carry`, a local's first value, report), never `Cx` itself. The
  rules (spawn `with:`, screens and their subjects, requests, analytics, loot) moved
  to `patina-manifold/src/dialect/forms/` with their 15 codes (P0332, P0333,
  P0862–P0870, P0886–P0888, P0891; P0465 followed with the names), each message verbatim.
- **Implicit names (item 2).** A name no local, var, setting, need, field or constant
  has asks `resolve(Query::Name)` first (Manifold's `dialect/names.rs`: `team` for a
  team kind's component; P0465 for `entity` in an item, a block and a component a block
  keeps on its cell), then the kind's `receivers` in the profile: a `carrier`
  (`entity`, `holder`: the unit's entity; P0441 in code on none) or a `global`
  (`block`, `item`: the host's own, which code of any other kind doesn't read).
- **`enter_body` is called.** Each body's start gives the dialect a `BodyHead` and
  keeps the `BodyStart::state` it returns in the checker for `BodyApi::state`;
  `finish_body` sees the typed body through the same `BodyApi`. No flag has moved
  into that state yet (Deferred).
- **The game-word guard (item 6).** `crates/patina-syntax/tests/game_words.rs` reads
  the `src/` of the nine core crates and counts Manifold's profile words (kinds,
  modifiers, sides, receivers, host forms; `entity`, `holder`, `data`, `unique`,
  `sum`, `any` and `player` left out, each with its reason) where a string literal is
  the word, or a literal starts `guest:`, and where an identifier's snake- or
  camel-case segments hold it; comments don't count. The counts, by crate and word,
  must equal `game_words.allow`, which only shrinks (`PATINA_REGEN_GAME_WORDS=1`
  refuses a rise). The rules are lexical, so the core's own senses count too (a code
  `block`, a syntax `item`, a wasm `component`, the language server's `server` and
  `request`): those counts overstate the debt.

**Commits.**

- b896fea4 `sema: core messages read the host's phrases: its name for itself, its sides, and what local code hears`
- 107dee6e `sema: host forms and implicit names resolve through the dialect`
- 934509a9 `syntax: a guard counts Manifold's words in the core crates' code`
- df906761 `manifold: P0465 is Manifold's code, raised by its dialect's names`
- this entry

**Oracle.** `oracle.py compare tools/oracle/baseline-207b5c6a.json`: "no difference in 261
cases" at 934509a9, a clean tree (binary sha256
`262add06dc05b3debfff2f964a7f280df5df5a0c68289b27ae3c7d9a55487d84`), and at b896fea4 plus
the host forms before. The P0465 commit moves only a code's owner in the registry.

**Tests.**

- `cargo test --workspace --no-fail-fast` at 934509a9: 2507 passed, 2 failed, 3 ignored;
  the two were `reference.rs`'s registry checks (P0465 was raised only by Manifold's
  dialect now), fixed in the next commit and re-run: 2509 passed, 0 failed, 3 ignored
  (stage 4a: 2503). New: the guard (two tests), the host phrases (`diag_test.rs`,
  three), and a kind's receivers and host forms (host `surface_test.rs`, one). No test
  moved.
- `docs/reference/errors/README.md` regenerated; `core_codes.in` lost the 15 moved
  codes and P0465 (16), and Manifold's `codes.in` gained them (89).
- clippy `-D warnings` on sema, host, manifold, syntax and db (`--all-targets`),
  `cargo fmt --all`, `split_tests --check` and `git diff --check`: clean.

**Size.** patina-sema `src`: 48,126 lines before, 47,849 after (−277; `check.rs`
18,672 to 17,897, with `dialect/body.rs`, 331 lines, added). No new file passes 1,000
lines (Manifold's `forms/` 61 to 279 each, `names.rs` 78).

**Guard allowlist** (places, by crate): patina-sema 2,448, patina-ir 630, patina-lsp
465, patina-db 365, patina-syntax 207, patina-interp 122, patina-host 63, patina-wasm
38, patina-backend 16 (4,354 in all). ir, wasm and interp keep theirs until stage 5;
sema's largest words are `component` (849, its old name for a unit), `item` (749,
mostly syntax items) and `block` (353).

**Deferred to stage 4c, and why.** Each needs the checker's game rules moved with the
state they read, which is most of what is left of `check.rs`'s Manifold code; this
stage stopped at a clean boundary instead of moving them half-way.

- **Item 1, per-body flags.** `Cx`'s game flags (`predicted`, `in_server`,
  `server_loops`, `timer`, `catch_up`, `cell`, `mask`, `cell_at`, `drag_refused`,
  `ticks_ok`, `fill_at`, `brush_fix`, `player_only`, `old`/`old_ok`, `task`) stay, with
  the rules that read them (timer desugaring, tick runs, source filters, block range
  flow, `player_only_errors`); they become the state `enter_body` returns, and contexts
  and sides come from the profile's side tables. `Cx` is still 58 fields.
- **Item 3, the `effect` hook** is not called: the rules at assign, emit, start, wait,
  may-wait, host call end, remote call, add component and context block stay in
  `check.rs`.
- **Item 4, `surface_marks`** is not called: `ModOutputs.predictable` and the
  interface's text readers (`predictable_mark`, `viewers_vars`, `block_key`,
  `internal_fns`, `marked`; `bridge(stage 4)`) stay. Moving them changes how db
  builds a dependency's signatures and the backend's predictable set, beside the
  surface writer.
- **The rest of item 2.** Game functions still in `check.rs`: realm, blocks
  (`block.stage`, `ThisBlock`, `BlockSig` readers), amounts, editor (P0946–P0948,
  `may_call`) and timers. `Query::Member` is defined but not asked. World edits
  (`world.fill`/`replace`, `WaitKind::Fill`) and `LOOT_ROLL` stay in core for the IR
  and `unique.rs` (`bridge(stage 5)`).

**Design calls for the next stages.**

- A body hook sees the checker only through `BodyApi`; a rule that needs more of the
  checker adds a `BodyChecker` method, not a field.
- A dialect answers every host form its profile lists.
- Implicit names: the dialect first, then the kind's declared receivers; the core
  knows a carrier from a global, never a word.
- A host-named type in a message is marked, not spelt: `Names::host_named` spells it
  with the profile's words.

### Stage 4c: per-body state, the effect hook and a precise guard (2026-12-06)

This stage did items 0, 1, 3 and 5 of its brief, and the part of item 2 that goes
with the per-body state. Item 4 and the rest of item 2 are left (**Deferred**).

**Built.**

- **Starting point (item 0).** At 20127f3d the release build, the oracle ("no
  difference in 261 cases") and the workspace tests (2509 passed, 0 failed, 3
  ignored) were as stage 4b left them; nothing needed fixing.
- **A precise guard (item 5).** `game_words.rs` counts a game sense only by a
  documented rule: `CORE_SENSES` lists, by crate and with its reason, each identifier
  every use of which is the core's own sense (a code block, a syntax item, a list
  element, Rust's `Item` and `Sync`, a wasm component, the language server's server
  and requests); `component` as the unit's old name counts apart, under
  `old:component` (`OLD_NAMES`); a segment of a path into Rust's libraries
  (`std::sync`) is Rust's. Each sense says why (`each_core_sense_says_why`).
- **Per-body state (item 1).** `Cx` loses `predicted`, `in_server`, `server_loops`,
  `catch_up`, `player_only` and `task` (58 fields to 57: `contexts`, `context_loops`,
  `findings`, `host_waits` and `ahead` are the core's own, neutral). Manifold's
  `enter_body` (`patina-manifold/src/dialect/body.rs`) keeps them in its `BodyState`
  and answers `BodyStart::waits` (whether the body's code may wait at all) and
  `BodyStart::ahead` (whether it runs ahead of the authority, outside any context).
  `BodyHead` says which body it is and whether it is a handler's function.
- **Behind `finish_body` (item 1).** A timer's run, tick runs, block timers and
  `seconds` (`dialect/timers.rs`), the player-only errors (P0505) and block range flow
  run there. It is called before the unique pass and may wrap the body's statements;
  a flow rule's finding is said with `BodyApi::report_finding`, which (unlike
  `report`) doesn't keep the core's unique pass off the body, as before. `Query::Member`
  is asked for a member the host gives a type none of (Manifold's members only
  players have, F2).
- **The effect hook (item 3).** `Dialect::effect(api, &EffectAtom, at) -> Verdict` is
  called at a wait (four `WaitStage`s, so a host refusal keeps its place among the
  core's own checks: the body, its code, the statement, the run), an assignment, an
  `emit`, a `start`, the end of a host call, a remote call, adding a unit, a context
  block and leaving one with `break`/`continue`, and a way out that gives no value.
  The profile's side table comes first: `SideDecl::refuses` (`surface.json`'s
  `"refuses": { "<effect>": { "code", "message", "help" } }`, effects named by
  `EffectAtom::name`, listed in `surface::EFFECTS`) refuses an effect on that side
  with its own error; Manifold declares none, and the hook judges the rest. Rules
  moved with their codes: P0493 (task ways out), P0707 (amount assignment), P0831 and
  P0840 (`server { }`), P0838, P0882 and P0885 (waits), P0871 (team membership), P0505
  and P0510 to Manifold's `codes.in`; P0470, P0806 and P0919 are raised by both and
  borrowed. Each message is verbatim.

**Commits.**

- ed52f3d7 `syntax: the game-word guard counts game senses only`
- 2b3b3677 `sema: a body's game state is the dialect's, and effects are judged through its hook`
- 85d52bf9 `syntax: a path into Rust's libraries is Rust's, and the guard's list is lowered`
- this entry

**Oracle.** "no difference in 261 cases" at 2b3b3677 (a clean tree but for the
guard's test, which the binary doesn't read; binary sha256 in
`target/oracle/4c-b.sha`). The guard commits change only a test.

**Tests.** `cargo test --workspace --no-fail-fast` at 85d52bf9: 2511 passed, 0 failed, 3 ignored (stage 4b: 2509). New: a
side's refusals (host `bundle_texts.rs`, one) and the guard's `std::` rule (in
`what_counts_as_a_word`). `docs/reference/errors/README.md` regenerated. clippy
`-D warnings` (sema, manifold, host, db, syntax, `--all-targets`), `cargo fmt --all`,
`split_tests --check` and `git diff --check`: clean; `review_depth` passes.

**Size.** patina-sema `src`: 47,849 lines before, 47,748 after (−101: the dialect's
`api.rs` and `body.rs` grew by 244 with the effect atoms and the `BodyChecker`
methods); `check.rs` 17,897 to 17,621 (−276). Manifold's `dialect/body.rs` (351) and
`dialect/timers.rs` (255) are new; no file passes 1,000 lines.

**Guard counts** (game words, old names; by crate). Stage 4b's lexical list counted
4,354 places. Made precise at the start of this stage: patina-sema 848 and 843,
patina-ir 255 and 99, patina-db 138 and 164, patina-lsp 103 and 176, patina-interp 51
and 45, patina-host 14 and 0, patina-backend 9 and 4, patina-wasm 2 and 0,
patina-syntax 0. After: patina-sema **814** and **830** (amount 160, block 320, guest:
52, client 46, request 40, item 29, server 27, realm 27, predicted 24, team 25, brush
15, editor 14, sync 8, loot 8, gizmo 7, component 6, spawn 5, screen 1), patina-db 137
and 164, patina-lsp 100 and 176, patina-interp 50 and 45; the rest unchanged.

**Deferred, and why.**

- **Item 4, `surface_marks`.** Not started. The predictable marks are found by
  Manifold's whole-mod predicted walk (`mod_bodies`), so a per-item hook called when
  the surface is written can't compute them; and the grade (`grade.rs`) reads
  `// predicted` and `// key` back from surface text to judge a release. The end
  state: the profile declares its surface marks (word, on what, breaking or not); the
  core writes `// <mark>` from a generic `ModOutputs::marks` (by unit and function),
  reads them back into a generic `FnSig::marks` / `UnitSig` marks for a dependency,
  and grades a lost breaking mark from the profile; Manifold maps its marks to
  `Predictable` (which moves to it), and `LinkInput::predictable` becomes the marks.
  `viewers_vars` and `block_key` follow the same way; `WAITS`, `COMPUTES_ONLY` and
  `INTERNAL` are the core's and stay. Touches sema (interface, grade, items), db,
  backend and Manifold: a stage's worth on its own.
- **The rest of item 2.** Still in `check.rs`, each tied to THIR the core lowers: the
  block property place and `on broken`'s P0498 (`broken`), `block.stage`, the editor's
  brush and gizmo flags (`cell`, `mask`, `cell_at`, `drag_refused`, `brush_fix`;
  P0946–P0948, `edit_in_cell`), realm calls, minting and amounts' places, world edits
  (`fill_at`, `WaitKind::Fill`) and `LOOT_ROLL`. They move with stage 5's THIR and IR
  split (`ExprKind::BlockProp`, `Place::BlockProp`, the editor's EDIT calls).
- `Cx` is 57 fields; most of what is left is the core's.

**Design calls for the next stages.**

- An effect is judged where it is written: the profile's side table first, then the
  dialect. A refusal ends the core's checks of that effect; a host that refuses says
  why itself.
- A wait is asked at stages, so a host's refusal keeps its place among the core's
  own: a new host rule about waits picks the stage it belongs to.
- `finish_body` runs before the unique pass and may wrap the body; a host flow rule
  reports with `report_finding`.
- A data-only host gets no timer runs: a timer form's run is the dialect's
  (Manifold's), as is its interval check (P0510).
- One `effect` hook with a typed atom, not a hook per effect: a host matches the
  atoms it cares about and passes the rest.

### Stage 5a: types and the checker's typed tree (2026-12-06)

This stage did items 1 and 2 of its brief, the mechanism of item 3 with its first
node, and item 5's lowering of the guard. The rest of item 3 and item 4 are left
(**Deferred**).

**Built.**

- **The profile's types (item 1).** `surface.types` (`patina-host/src/types.rs`)
  declares the host's handle types by role (`"handles": { "Entity": "carrier",
  "Player": "narrowed" }`; one of each at most, a narrowed one only with a carrier),
  their other names (`"aliases": { "Holder": "Entity" }`), the clock literal's type
  (`"clock": "TimeOfDay"`), the units the host adds (`"units": { "t": "ticks" }`)
  and flat layouts for representation words (`"point": { "name": "Point", "flat":
  ["f64", "f64", "f64"], "vector": true, "plain": true }`; `unique`, `vector`,
  `plain`). `Ty::builtin` knows only the language's types; the prelude builds the
  handles and the clock's type as host types (P0404 still refuses a mod type of a
  built-in name, through `HostPrelude::is_built_in`). The core keeps the physical
  units; `in_ticks` and `ticks_count` read the host's. The lexer's spelling table
  is unchanged: the parser can't see a profile, and a unit it glues is only a
  spelling until the checker reads it.
- **`Ty::Host` (item 2).** `Ty::Entity`, `Ty::Player` and `Ty::TimeOfDay` are gone:
  each is a `Ty::Host` whose `Repr` is `Carrier(name)`, `Narrowed(name)` or
  `Clock(name)`, appended to the prelude's types after its declared ones (so their
  ids are unchanged), and code asks roles (`is_carrier`, `is_narrowed`,
  `is_a_carrier`, `is_clock`; `HostPrelude::carrier()`, `narrowed()`, `clock()`).
  `Repr::Point`, `Hit`, `Stack` and `BlockPos` are `Repr::Flat(FlatLayout)`, read
  through what the layout says (`is_unique_host`, `is_float_vector`,
  `is_whole_vector`, `plain` for postcard sizes); the IR reads a layout's slots
  for its flat values and shapes. `Ty::Amount` is `Ty::Conserved` (`Names::
  conserved_name`). `Repr`'s `Debug` and the kept-frame type text are written out so
  each says what it said before (a frame's layout hash reads them).
- **Host nodes (item 3, the mechanism).** `ExprKind::Host(Box<HostExpr>)`: a node a
  dialect builds from a `static HostNode { name, shown, steady }` it declares, with
  its values in `args`. The core walks the args and reads the flags (`steady`: a
  `wait until` needn't watch it, a loop reading it may never end; `shown`: how a
  message names it); the unique pass reads its args and gives a plain value.
  Manifold's nodes are in `patina-manifold/src/dialect/nodes.rs`; the first is
  `TEAM` (was `ExprKind::OwnTeam`, which the dialect already built). The IR lowers a
  host node by name in `expr_host` (`// bridge(stage 5b)`: the backend's hook
  replaces it).
- **The guard (item 5)** is lowered to the new counts (below).

**Commits.**

- c5e58237 `sema: host handles, the clock and flat layouts come from the profile (`Ty::Host`), and a conserved kind's unit is `Ty::Conserved``
- 4d896718 `sema: a host's own node of typed code is `ExprKind::Host`, and Manifold's `team` is the first`
- this entry

**Oracle.** "no difference in 261 cases" at c5e58237 (binary sha256 prefix
2a3d1a924877a948) and at 4d896718 (the same tree but for the guard's list, which the binary doesn't
read).

**Tests.** `cargo test --workspace --no-fail-fast` at c5e58237 and again at 4d896718:
2513 passed, 0 failed, 3 ignored, once the guard's list was lowered (each run failed
only the guard, whose counts had fallen; it passed after `PATINA_REGEN_GAME_WORDS=1`).
Stage 4c: 2511; new: the profile's types (`types_test.rs`, two). clippy `-D warnings` (host,
sema, ir, manifold, db, lsp, interp, syntax, `--all-targets`), `cargo fmt --all`,
`split_tests --check` and `git diff --check`: clean; `review_depth` passes; the
error index needed no change.

**Size.** patina-sema `src`: 47,748 lines before, 48,055 after (+307: the layouts and
role predicates in `ty.rs`, 815 to 977, and the prelude's accessors; no game rule
left the checker this stage). `check.rs` 17,621 to 17,636. New files:
`patina-host/src/types.rs` (254), Manifold's `dialect/nodes.rs` (15); none passes
1,000 lines.

**Guard counts** (game words, old names; by crate). Before: patina-sema 814 and 830,
patina-ir 255 and 99, patina-db 137 and 164, patina-lsp 100 and 176, patina-interp 50
and 45, patina-host 14 and 0, patina-backend 9 and 4, patina-wasm 2 and 0,
patina-syntax 0. After: patina-sema **761** and **830** (amount 160 to 126 with
`Ty::Conserved` and `conserved_name`, block 320 to 310 with the flat layouts, team 25
to 16 with `TEAM`), patina-ir **239** and 99 (amount 85 to 74, block 74 to 69),
patina-db **135** and 164 (amount 72 to 70); patina-lsp 100 and 176, patina-interp 50
and 45, patina-host 14 and 0, patina-backend 9 and 4, patina-wasm 2 and 0 unchanged.
The IR's host-node bridge names `"team"` once (counted), in place of `OwnTeam`.

**Deferred, and why.**

- **The rest of item 3.** Every other game node is still built by the checker
  itself, so the dialect can't build it until its builder moves (item 4): `HeldItem`
  (`held_member`, `held_item_expr`), `BlockProp` and `Place::BlockProp`
  (`block_property`), `BlockOf`, `ThingBlock`, `BlockAs`, `BlockCentre` and
  `BlockCell` (`thing_member`, `found_block_member`), `ScriptCall`, `WaitKind::Fill`,
  `Pat::Player` and `Stmt::Server`. The way there: `Query::Member` is asked today
  only to explain a missing member (`no_member`), and its answer is thrown away;
  it must be asked *before* the core's own game branches of member lookup and its
  expression used, and `Query::Name` likewise for `block`. A node then needs only the
  flags its rules read: `reads` (the effect summary's `block`, for `BlockProp` and
  `BlockOf`), `wide` (the db's `wide_things` for `ThingBlock`) and an LSP hover hook
  (`BlockProp`, `BlockOf`). `Ty::FoundBlock` and `Ty::BlockState` become host types
  with them.
- **Amounts.** `Mint`, `AmountVar`, `AmountHeld` and `AmountOp` stay. They are the
  operations of a conserved unit (make, merge, split, burn), which every host with a
  conserved kind has: the end state is core nodes of `Ty::Conserved` whose words
  (`mint`, `burn`) come from the profile, not host nodes. To settle with 5b's
  `HostOp`, which replaces `Inst::Amount`.
- **Item 4, moving the rules tied to Ty/THIR.** Not started: `on broken`'s P0498 and
  `block.stage` (the block property place), the brush flags and P0946–P0948,
  realm calls, amount places, world edits and `LOOT_ROLL` each sit in the checker's
  member, place and loop code. They move with the builders above, which is the next
  stage's work: one hook change (`Query::Member`/`Name` answered first, and a place
  hook for `block.x = …`), then the builders and their rules move to Manifold
  together, each `Diagnostic::error` verbatim.
- `blocks.rs` still reads a tick literal by its `t` suffix (interval and timer
  checks); the file is Manifold's and moves whole.
- The hit layout's pieces (`shape`) and its frame text stay named in the IR (bridge,
  stage 5b), as does the player's five-value flat form.

**Design calls for the next stages.**

- A host's types are its profile's: a handle has a role, not a name the core
  knows; a flat layout is data the IR reads. The core asks roles and layout flags,
  never a type's name.
- Built-in host types are appended after the prelude's declared types, so the
  prelude's own ids, and every frame and wire id that names them, are unchanged.
- A host node is `ExprKind::Host` with a `static HostNode` the dialect declares;
  the core reads only its flags, and a new flag is added when a moved node's rule
  needs one. The backend tells nodes apart by name.
- Units the core owns are physical; a host's units (ticks) are its profile's. The
  lexer's spelling table stays whole: a spelling is not a meaning.

### Stage 5b: the host-neutral IR (2026-12-06)

The plan changed at the start of this stage: after 5b come stage 6 (the generic
backend) and stage 7 (the toy host), and a later 5c moves the checker's remaining
game-node builders. So this stage aimed at the toy host lowering through `patina-ir`
without meeting a Manifold name, not at emptying every counted word in the IR.

**Built.**

- **Member lowering is profile data (item 1).** A new `"lowering"` section of the
  surface profile (`patina-host/src/lowering.rs`, `LoweringSurface`) says, by a
  member's target, what lowering does beyond a call: `inline` (a computation the core
  knows: an axis, a step, a direction, a random offset, an area's tests, a cell's
  floor and centre; the IR's `Pure` is now this `Inline`), `carrier` (handed the run's
  carrier), `sited` (may refuse; handed its site), `anchors` and `anchor` (places
  the host may pin to something it draws), `job` and `receiver` (a job the code
  waits for, started by the backend's glue) and `setting_arg` (an argument naming a
  setting). `tool` names the host types a tool's code reads as stroke values
  (Manifold's `Block` and `Blueprint`). `Names::of` reads it all; every `"guest:*"`
  target is gone from the IR, and Manifold's profile lists its 39 members. The fill
  jobs' glue names (`FILL`, `REPLACE`, `REVERT`) live in `patina-manifold/src/fill.rs`.
- **Context blocks (item 3).** `Stmt::Server` is `Stmt::Context { context, .. }`; a
  context in the profile may name `begin` and `end` entries (`"server": { …,
  "begin": "patina.predicted.server_begin", "end": "patina.predicted.server_end" }`).
  Lowering calls `begin() -> i32`, runs the block when it is nonzero, and calls `end`
  at its end and on every return through it, innermost first. A context with no
  entries runs inline. `SERVER_BEGIN`/`SERVER_END` are Manifold's
  (`patina-manifold/src/predicted.rs`); the interpreter's world answers any
  context's entries.
- **`Inst::HostOp` and `Inst::Conserved` (item 4).** `Inst::World` is gone: an
  op of the host's own is `Inst::HostOp { op: HostOp { name, imm }, args, results }`,
  a name and fixed values (`Imm::Text`, `Imm::Int`). Lowering emits the names in
  `patina_ir::host_ops`: `random` (every host that runs `random(in:)` answers it),
  and `prop.get`, `prop.set`, `prop.of` for the checker's block-property nodes
  (`bridge(stage 5c)`). `Inst::Amount` is `Inst::Conserved { op: ConservedOp, .. }`
  (the variants unchanged; `component` is `unit`). The printer says `host <name>
  <imm>` and `conserved <op>`; the interpreter logs `op:<name> <imm>`.
- **Host debug records (item 3).** `EffectRecord` and `Module::effects` left the IR:
  a module carries `host_records: Vec<HostRecord { kind, payload }>`, written after
  the core's records in order (`HostRecord::FIRST_KIND` is 7; the core's are 1 to 6),
  and `debug::parse` hands them back unread in `Parsed::host`. `patina_wasm::debug`
  exposes its `uleb`/`string` writers and `read_uleb`/`read_string` readers for a
  host's records. The resolved effect place is `patina_backend::EffectRecord` (the
  db places the dialect's `EffectSite`s, as before); Manifold encodes kind 7 in
  `patina-manifold/src/effect_records.rs` (`encode`, and `decode` for tests).
- **Host layouts (item 2).** A flat layout may say how its value is kept across a
  wait (`"kept": ["f64", …, "handle", "i64", …, "str"]`, which must cover its slots;
  `Kept`) and what a kept frame's shape says of it after its name (`"kept_note": "by
  id, with its region"`). The IR's hit pieces and the hit frame text read them; no
  `"hit"` remains in the IR. Manifold's `Hit` declares both. Stack and BlockPos
  were already flat layouts of the profile (5a); Player is the narrowed handle,
  whose layout is its role's and stays the core's (below).
- **Host nodes (item 5).** `HostNode` gains `lowering: NodeLowering`, and
  `expr_host` lowers what it says, never a name; `NodeLowering::CarrierId` (the
  run's carrier by its lasting id, no code) is Manifold's `team`.
- **Every `bridge(stage 5b)` mark is retired**: `flat`'s carrier layout (now a
  documented core role layout), `expr_host`, `shape`'s hit pieces and `type_text`'s
  hit frame text.
- **The guard (item 7)** is lowered (below).

**Commits.**

- ea16f3bd `host: what lowering does for a host's members beyond a call is the profile's (`lowering`), and the IR reads it`
- 7db8f084 `ir: a host's context block lowers through the entries its profile declares`
- fc33b097 `ir: a host's own op is `Inst::HostOp` (a name and fixed values); conserved values stay core as `Inst::Conserved``
- 53a6224d `ir: a host's debug records are opaque (`HostRecord`); Manifold writes its effect records itself`
- decda6ff `host: a flat layout may say how its value is kept across a wait (`kept`, `kept_note`), and the IR reads it`
- 2976c947 `sema: a host node says how it lowers (`NodeLowering`), and the IR never matches a node's name`
- this entry, with the guard's lowered list

**Oracle.** "no difference in 261 cases" on the tree of 7db8f084 (the first two
commits) and at 2976c947 (binary sha256 prefix 730b0e60f7f49d24). The commits between
were split from those two trees by hunk and were not captured one by one; the
section bytes and every lowered module are the same at the tip.

**Tests.** `cargo test --workspace --no-fail-fast` at 2976c947: 2519 passed, 0 failed, 3
ignored, once the guard's list was lowered (the run failed only the guard, whose counts
had fallen; it passed after `PATINA_REGEN_GAME_WORDS=1`). Stage 5a: 2513; new: the
profile's lowering section (`lowering_test.rs`, two), a layout's `kept`
(`types_test.rs`, one) and Manifold's profile against its prelude and glue
(`surface_lowering.rs`, three). clippy `-D warnings` (host, sema, ir, wasm, backend,
interp, manifold, db, fuzz, syntax; `--all-targets`; it caught a `.into()` left by
ea16f3bd, fixed in fc33b097), `cargo fmt --all`, `split_tests --check` and `git diff
--check`: clean; `review_depth` passes.

**Size.** New files: `patina-host/src/lowering.rs` (227),
`patina-manifold/src/effect_records.rs` (61); none passes 1,000 lines.
`patina-ir/src/lower.rs` 12,927 lines; `lib.rs` 895.

**Guard counts** (game words and old names). patina-ir: 239 and 99 before, **123**
and **89** after (guest: 35 to 0, server 22 to 0, amount 74 to 31, block 69 to 57,
realm 2, editor 1 and team 1 to 0). patina-interp: 50 and 45 before, **42** and 45
after (amount 31 to 25, server 9 to 7). patina-wasm: 2 and 0 before, **0** after.

**What the toy host's tier-1 runner meets in patina-interp (item 6).** `Machine`
and the `Host` trait name nothing of Manifold's. `Front` takes the host's prelude,
profile and dialect, and lowers through the profile alone. What is left:

- `front::ASSETS`, the default asset list `Front::check` uses, names Manifold's asset
  kinds (`action`, `item`, `sound`, `tag`); a toy host calls `check_with` and its own
  assets.
- `world::Stub` is the core task runtime plus test conveniences, some Manifold's:
  `players` answers `patina.host.find_player` (the narrowed role's), `amounts` keeps
  conserved cells by Manifold's path, `cell` answers the block-property ops
  (bridge, 5c), and its doc names Manifold's names in examples. None is reached by
  code that doesn't use those features; they stay until stage 7 shows what the toy
  needs.
- `scripted.rs` (an engine import stub by contract names) and `creature.rs` (the
  prelude's creature members) are Manifold's test hosts and move with the Manifold
  layer at the cut (stage 8).
- The counted words left are the conserved unit's (`amount` in field and function
  names), the old `component` name for a unit, and `server`/`predicted` in docs.

**Deferred, and why.**

- **The checker's game nodes (5c).** `HeldItem`, the block nodes (`BlockProp`,
  `BlockOf`, `ThingBlock`, `BlockAs`, `BlockCentre`, `BlockCell`), `ScriptCall`,
  `WaitKind::Fill`, `Pat::Player` and the brush nodes are still the checker's own, so
  the IR still lowers them by kind (their `block`, `brush` and `item` words are most of
  the IR's count). They become host nodes when 5c moves their builders; the
  `prop.*` host ops are that bridge.
- **Host entry names.** The `patina.*` glue entries the IR calls (`find_player`,
  `client.owners.`, `client.remote.`, `add.`, `mod_loaded`, `brush.*`, the task
  runtime) are the core's protocol with a backend, not a host's words; a host that
  doesn't use a feature never meets its entry. Renaming the Manifold-flavoured ones
  (`brush.*`, `find_player`) waits for their nodes (5c) and the generic backend (6).
- **The conserved unit's sema nodes** (`Mint`, `AmountVar`, `AmountHeld`,
  `AmountOp`) keep their names: renaming them is a checker change, for 5c.
- **e2e/manifold was not run.** It builds against the engine linked at `engine/` and
  an Enki checkout linked at `enki/` (rung 16's brushes; Enki's integration worktree),
  and its lock pins both. With `hit-region` and Enki's main checkout linked, `cargo
  test --locked` refused: the lock does not resolve against that pair, and
  resolving a new one would change the lock and start a cold engine and Enki build
  of eleven test binaries, well past the hour the brief allows. The oracle stands
  for it: every lowered module and debug section is byte-identical. The links were
  removed after.

**Design calls for the next stages.**

- **What lowering does for a host member is profile data, not a backend hook.** The
  brief planned `fill_names`. The front end that lowers with no backend
  (`patina-interp`'s `Front`, the toy host's tier-1 runner) already carries the
  profile, `host_forms` set the precedent of naming targets in the profile, and a
  data-only host needs no code. `fill_names` keeps what only a backend can know
  (kept assets, watched parts, text).
- **Conserved values are core.** `Inst::Conserved` over `Ty::Conserved` stays a core
  instruction, not a `HostOp`: a host other than Manifold wants conserved values (the
  toy surface's `points` kind is `conserved`), linearity is the checker's, and the
  ops (make, take, put, split, merge, burn) are the same for any host. What a host
  does is how it stores a cell, which its backend lowers.
- **`Inst::HostOp` is a name and fixed values.** The core gives it no meaning;
  `host_ops` lists the names lowering emits. A backend lowers those it knows and
  refuses the rest. `random` is the one every host answers.
- **The handle roles' layouts are the core's**: the carrier is a handle and a
  lasting id, the narrowed carrier five values. They are woven through the task
  runtime (`AGAIN`, `PLAYER_AGAIN`, `Piece::Player`) as role semantics; a host names
  its handle types and roles, never their layouts.
- **A host's debug records are opaque** to the core: a kind of 7 or more and bytes.
  The core writes and reads them in order and nothing else.
- **A host node says how it lowers** (`NodeLowering`), one of the computations the
  core knows; a node needing a call gets a variant naming the call when one moves.

### Stage 6: the generic backend (2026-12-06)

After this stage a second host can make checked Patina into a wasm component using
core crates only: `patina_link::generic::GenericBackend` over a bundle and a prelude,
with no backend code of the host's own.

**Built.**

- **A home for the generic half of a backend: `patina-link` (item 1).** A new core
  crate, above `patina-wasm` and `patina-backend` and below every backend. Not
  `patina-backend`: that crate is the seam the database and the language server
  depend on, and they only check, so they should not compile codecs and a task
  runtime. Not `patina-ir`: it is the lowering, and the link's glue is what a backend
  does after it. Not `patina-wasm`: it knows no checker types, and the codecs and the
  ABI shapes read `Ty`. Moved into it, each unchanged (about 3,400 lines):
  - the postcard codecs (`codec/`: `mod`, `skips`, `rows`, `data`, `cells`,
    `data_time`; Manifold keeps only its part encoder and decoder, which read its
    part schemas);
  - the cross-call wire (`wire/`; Manifold's `spell` moved to its `offers.rs`);
  - starting values (`start.rs`), now with `start::store`, which writes them into a
    frame (was `Glue::store_start`);
  - the link's tail (`finish::finish`: inline, then the string, maths, map and list
    libraries, `kept_push` when the backend keeps memory); assembling and
    componentizing were already `patina-wasm`'s, and the atomic write and custom
    sections stage 1's;
  - the host-instruction rewrite walk (`rewrite::rewrite`, `say_at_traps`) and what a
    module calls (`scan`);
  - the guards of calls onto another entity (`guards`), a frame's fresh memory
    (`frames::NEW`), the entries core code calls that a backend provides (`entries`:
    `FAIL_HERE`, `FAIL_JOINED`);
  - the task runtime over its state block (`tasks::task_runtime`, `race_runtime`,
    `ticks`): Manifold's `Glue::task_runtime` fills a `TaskRuntime` (its held player
    frame, its too-deep text, its event count) and calls it.
- **Generic canonical-ABI lowering (item 2).** `patina_link::abi`. When a host loads,
  `plan` matches each prelude member with its WIT function through
  `patina_wasm::abi::import_sig` and `Layouts`: every parameter (the receiver first
  when it carries values) and the result get a `Shape`, or the host is refused with
  the member, the parameter and both types named. `glue` makes the function a call is
  rewritten into (`patina.call.<Type>.<member>`): it lowers the body's flat values to
  the canonical ABI's, passes a return area when the result is wider than one value,
  calls the import and lifts the answer, flat or through memory. Carried: `int` as
  `s64`, `u64`, `s32`, `u32`, `s8`, `u8` (a narrower one traps on a value that
  doesn't fit), a host handle as `u64`/`s64`, `float` as `f64` or `f32` (the new
  `UnOp::F32ToF64` reads an `f32` result back exactly), `bool`, `string`, a plain
  enum as a WIT `enum` and a struct as a `record` (by name, `in_out` is `in-out`, any
  order), `T?` as `option<T>` (niches included), lists of those as `list<T>`
  (repacked between Patina's eight-byte rows and the canonical layout, the same
  memory for `s64`, `u64` and `f64`), and `fails E` as `result<T, E>`. Manifold keeps
  its bespoke lowerings.
- **`GenericBackend` (item 3).** `patina_link::generic`. `host.json` gains a `guest`
  section (`patina_host::description::Guest`: `world`, `entry`). `new` checks the
  prelude, finds the world, checks that the entry is `func(entry: string) -> s64`,
  plans every member and sets which the host admits in `read` mode. Its link adds the
  bodies, rewrites host calls into glue and faults into traps (the reason, line and
  site are in `patina.debug`), makes `patina.generic.frames` (one frame per unit,
  made at the first call with every var and setting at its starting value,
  `start::store`), exports the entry (`patina.generic.run`: the body by its
  qualified name, `Greeter.start` or `Greeter.total`, run about no entity; its `int`
  back, else 0; an unknown name traps) and `cabi_realloc`, finishes, checks that
  every function called is defined, assembles with `patina.debug` and componentizes.
  The test (`patina-link/tests/generic_backend.rs`) writes a WIT package, a host.json
  and a prelude, builds a script that calls each kind of value through
  `patina_db::Db`, and validates the core module and the component with
  `wasmparser`; three more check that a host with `u16`, a wrong parameter count, an
  enum whose cases differ, a result the member doesn't fail with, no guest world or
  a wrong entry is refused at load with the reason.
- **The guard (item 4).** `patina-link` joins the game-word guard.

**Commits.**

- 5dc302ff `link: a crate for the generic half of a backend; the codecs, the wire, starting values, the link's finish and the rewrite walk move into it`
- a89950ed `link: what a backend asks of a module's code, the guards of calls onto another entity, and a frame's fresh memory move into core`
- 97a47166 `link: the task runtime a resumable function calls is the core's, over its state block`
- d1c471c7 `ir: an f32 a host gives back widens to an f64 exactly (UnOp::F32ToF64)`
- 24ac3430 `link: a member's starting value is stored into its frame by the core (start::store)`
- 338a9a1f `link: generic canonical-ABI lowering of a host call, from its WIT and the prelude`
- a4c15bdc `link: GenericBackend, a whole backend for a host described in data alone`
- this entry

**Oracle.** "no difference in 261 cases" against `baseline-207b5c6a.json` at 97a47166 (the
three moves) and at a4c15bdc (the stage's tip; binary sha256 prefix 92ca8a5b08312734):
Manifold's output is byte-identical.

**Tests.** `cargo test --workspace --no-fail-fast` at a4c15bdc: 2523 passed, 0 failed, 3
ignored (stage 5b: 2519; new: the four of `generic_backend.rs`). clippy `-D warnings`
(`--all-targets`: link, host, ir, wasm, interp, manifold, syntax), `cargo fmt --all`,
`split_tests --check` and `git diff --check`: clean; `review_depth` passes.

**Size.** New files: `abi/shape.rs` (378), `abi/values.rs` (437), `abi/call.rs`,
`generic/mod.rs`, `generic/load.rs`, `generic/link.rs`; the largest file of
`patina-link` is `wire/mod.rs` (759). None passes 1,000 lines; no function passes
200.

**Guard counts.** `patina-link` enters at 14 game words (`block` 10: the codecs'
`BlockPos` and the wire's block values; `item` 4) and 6 old names (`components` of
`LinkInput`). These are moved code's: Manifold's crate was not guarded, so the words
are no new ones, and the guard now sees them. No other crate's counts changed: the
crates this stage touched besides (`patina-ir`, `-wasm`, `-interp`, `-host`) gained
no word and lost none.

**Deferred, and why.**

- **Code that waits.** The brief has the generic backend use the core task runtime.
  It is in core (`tasks`), but a waiting body needs somewhere to keep its frames
  between calls and something that wakes it (a tick, a clock), and the toy world's
  only export is `run`. Which export resumes tasks, and how the host says time
  passed, is the toy host's world (stage 7); until then a body that waits is a link
  error naming it.
- **Host ops and conserved values** (`random`, `Inst::Conserved`) are a link error:
  a data-only host has no way to answer them yet. Stage 7 decides whether the toy
  host declares `random`.
- **A fault's reason at run time.** A fault traps; the reason is in the debug section
  by site, but the trap doesn't say which site. A host that wants the words declares
  a fault import in a later stage.
- **WIT the lowering doesn't carry:** resources, variants, tuples, flags, `char`,
  `s16`/`u16`, lists of lists or of options, records inside lists, and more than 16
  core parameters. Each is refused when the host loads, with the reason.
- **Moving Manifold's lowerings onto the generic path** is an optimisation, not this
  split (the proposal says so).
- **e2e/manifold was not run**, as in 5b: the oracle stands for it.

**Design calls for the next stages.**

- **Frames live in the instance's heap, which the generic backend never resets.**
  The core runtime resets the heap after each export call; a data-only host keeps
  its state between calls, and a frame's strings and lists point into the heap, so
  nothing resets it and memory grows with every call's allocations. That is right
  for the toy host's short runs. A long-running host (Bevy) needs frames copied out
  through the moved codecs into a kept region (`runtime::kept_functions`) and the
  heap reset after each call: the first change stage 7 or the Bevy host should make
  if a run's garbage matters.
- **The entry is one export, `run(entry: string) -> s64`, named in `host.json`.**
  Bodies are found by their qualified names (handlers' and functions' with no
  parameters), run about no entity (handle and id 0), with every unit's frame.
  Units are singletons: the toy host has one of each actor. Entities with their own
  frames need a carrier, which is the Bevy host's.
- **`host.json`'s `guest` is how a data-only host names its world.** Manifold's
  backend names its own worlds and ignores it.
- **A member's WIT function is `host.json`'s `function` with the contract version
  added** (`toy:host/store#get` and `0.1.0` give `toy:host/store@0.1.0#get`), as
  Manifold's are.
- **Members whose lowering is `inline`** (the profile's `"inline": "nothing"` for a
  global like `console`) need no WIT; any other member must resolve to a WIT
  function, or the host doesn't load.

### Stage 7: the toy host (2026-12-06)

After this stage a host Patina knows only from data runs Patina: `hosts/toy/` is a
bundle (WIT, `host.json`, prelude), `patina-toy` is the little code left for a host to
write, and 32 conformance cases run the same on the interpreter, on the built core
module (wasmi) and on the built component (wasmtime).

**Built.**

- **The bundle (item 1).** `hosts/toy/`:
  - `wit/toy.wit`: `toy:host@0.1.0` with `console.print`, `store.get -> option<s64>`
    and `store.set`, `clock.now`; the world `toy-guest` imports them and exports
    `run(entry: string) -> s64`;
  - `host.json`: the members' functions, a `guest` section that now also names
    `print` (where the core's `print` goes) and `persist` (`load`, `save`), and a
    `surface` with the kind `actor` (vars, settings, functions, events, `on start`,
    `on tick`, `on every <n>t`), the handler form `tick` (`every_tick`), the side
    `stage`, the modifiers `saved` (class `persist`) and `sole` (class `affine`), and
    its `reserved` and `words`;
  - `toy.pta`, and `README.md`: "how to describe your engine to Patina".
- **What the core gained for it (no toy special case).** `ModifierClass::Persist` and
  `VarSig.persist`; `Guest.print` and `Guest.persist`. The generic backend
  (`patina_link::generic`) now prints through `guest.print`; loads a persisted var
  through `guest.persist.load` when its frame is made and saves it after every run,
  keyed `<unit>.<var>`; queues what `emit` raises in the module's memory and hears it
  after the run, FIFO, by every handler of the event in the mod's order (another
  unit's `on counter.bumped` too); undoes a failed call (`patina.frames.save` and
  `restore` copy the frames; a nested run's begin and end cut the event queue back,
  `generic/undo.rs`, `events.rs`); and makes what a call through a trait value asks
  (`trait_fns`, from the codec). The interpreter's front end compiles a trait's
  defaults into each offerer, as the build does, and its stub hands printed lines to
  an `on_print` hook.
- **`patina-toy` (item 2).** `ToyHost` (bundle, prelude, `GenericBackend`, front end),
  `build`, and the runner `run`: a `Plan` (`// run: ticks 3, call Counter.total`), a
  `Schedule` read from the units (each actor's `on start`, `on tick`, `on every <n>t`
  timers, the callable bodies), `drive`, and a `Transcript` (lines, answer, fault,
  store). 1,045 lines with its command.
- **Two tiers (item 3).** Tier 1 (`run::interp`) is the PIR interpreter over the front
  end's output, the toy's members answered in Rust through `World`'s hook; it does
  itself what the link adds (a `saved` var's load and save, hearing events, dropping
  what a failed nested run raised). Tier 2 is the built core module on wasmi
  (`run::wasm`, in the crate) and the component on wasmtime 48 (component model,
  `tests/support/component.rs`, a dev-dependency only). They share nothing past the
  front end.
- **`conformance/core/` (item 4).** 22 programs (hello, ticks, every, saved, fault,
  fails_match, fails_handled, fail_undoes, optionals, structs, enums, lists, maps,
  strings, numbers, settings, functions, loops, traits with a default, generics,
  events, sole) with their `.out`, and 10 mistakes with their first error's `.err`
  (an unhandled failure, mixed types, an unknown kind word, a misplaced modifier, a
  reserved name, a `sole` value used twice, a closure of the wrong type, a setting
  assigned, an incomplete match, `try` in a handler). `tests/conformance.rs` runs each
  program on all three runners and requires one transcript; each mistake's first
  error must be the same from the build and the interpreter's front end.
  `PATINA_BLESS=1` writes them.
- **`patina-cli::main_with(&[&dyn HostFactory])` (item 5).** `HostFactory` is `id`,
  `claims(dir)`, `usage`, `version`, `run(cmd, args)`. `main_with` runs `fmt` (moved
  here from `patina`, which re-exports it), `--version` and the usage itself, picks
  the host (`--host <id>`, else the only one, else the first folder a host claims by
  its manifest) on the compiler's stack. Manifold's binary is still `patina`:
  `main.rs` is `main_with(&[&ManifoldHost])`, its commands unchanged in
  `patina::host` (it claims `mod.toml`). The core's binary is `patina-toy` (a target
  of `patina-toy`): `check`, `build`, `run <dir> [<entry>] [--ticks n] [--fresh]` on a
  folder whose `patina.toml` says `host = "toy"`.
- **The demo (item 6).** `hosts/toy/examples/counter`: `patina-toy run
  hosts/toy/examples/counter Counter.total`, twice:

  ```
  starting at 0
  tick 1: count 1
  tick 2: count 2
  every other tick
  tick 3: count 3
  = 3
  store Counter.count = 3
  ```
  ```
  starting at 3
  tick 1: count 4
  tick 2: count 5
  every other tick
  tick 3: count 6
  = 6
  store Counter.count = 6
  ```

  The store is kept in the project's `target/store.txt`; `tests/cli.rs` runs it.

**Commits.**

- 9687b591 `core: a persist modifier class, the guest's print and persist members, trait defaults in the front end`
- 1d38f5d0 `generic backend: print, persisted vars, events, undone failed calls and trait values`
- f05eb10a `toy host: the bundle in hosts/toy and patina-toy, with its runner on two tiers`
- 3a043599 `conformance/core: 22 programs and 10 mistakes on the toy host, run three ways`
- 40f6f642 `patina-cli: main_with(&[&dyn HostFactory]); patina-toy is the core's command, patina stays Manifold's`
- 618277e3 `toy host: the counter example, a saved count printed on every tick`
- 0246d2a0 `core: the stage's new code names no more of Manifold's words`
- bc3c7ce9 `corpus, oracle: conformance/core is the toy host's, so Manifold's ladder and the oracle skip it`
- this entry

**Oracle.** "no difference in 261 cases" against `baseline-207b5c6a.json` at bc3c7ce9
(binary sha256 prefix 6e272691ea06f00b): Manifold's output is byte-identical. The
oracle's corpus and the Manifold ladder now skip `conformance/core`: those cases are
the toy host's, written on its prelude, and `patina-toy`'s tests run them (the first
capture of this stage built them with Manifold's `patina` and reported them as 11 new
cases; every case of the baseline was already identical).

**Tests.** `cargo test --workspace --no-fail-fast` at bc3c7ce9: 2529 passed, 0 failed, 3 ignored (stage 6:
2523 passed; new: `patina-toy`'s conformance (2) and command (2), `patina-cli`'s host
choice (2); `fmt`'s unit tests moved with it). clippy `-D warnings` (`--all-targets`:
cli, patina, toy, link, interp, sema, host, db, fuzz, corpus), `cargo fmt --all`,
`split_tests --check` and `git diff --check`: clean; `review_depth` passes; the
game-word guard passes with patina-interp's old names down from 45 to 35 and
patina-link's from 6 to 5.

**Size.** The largest new files: `generic/events.rs` (283), `patina-toy/src/factory.rs`
(257), `run/interp.rs` (253), `patina/src/host.rs` (238), `generic/guest.rs` (237).
None passes 1,000 lines; no function passes 200.

**Deferred, and why.**

- **Code that waits, and tasks.** Still a link error. Giving them a meaning on the toy
  (the runner advances `clock.now` and resumes due tasks) needs a second export
  (`resume` or a `tick` the module runs itself), frames kept across calls for each
  task, and the core task runtime wired into the generic link: more than cheap, so it
  is the next gap, for the toy and for Bevy alike.
- **`random`, and a conserved kind.** The toy declares neither; host ops and
  `Inst::Conserved` stay a link error on the generic backend.
- **No `self` receiver.** `self` is a core word (positional), so no profile may
  declare it; the brief's "implicit receiver if the profile supports one" is
  answered by the core's own `self` in struct functions.
- **`tick` is a word Manifold uses too** (`on tick`); the brief named it. Every other
  word of the toy (`actor`, `saved`, `sole`, `stage`, `toy`) is not Manifold's.
- **A persisted var of a type the host can't keep** is refused at link, as P0990 with
  no place ("`Counter.count` is persisted, and this host keeps only values of type
  `int`"). The end state is a checked error at the var: the checker needs the
  `guest.persist` types, through the profile or the backend's dialect.
- **A store write in a failed call is not undone**: frames are put back and raised
  events dropped, but `store.set` already reached the host. A host that wants that
  undone hears the nested run's marks, which the generic backend doesn't export yet.
- **Print levels are dropped**: `print`, `warn` and the rest all go to
  `guest.print`, one member with one string.
- **Timer intervals are read from their text** (`on every 3t`) by the runner, and
  only whole ticks are run; a data-only host has no say in units yet.
- **Tier 1 rides `World`'s stub** through its hook and `on_print`, not a toy `Host`
  on `Machine`: `World` builds the frames (starting values, lists, strings), which
  would otherwise be copied. Splitting `World`'s frame building out of its stub is
  the cleanup; neither interp leak (`front::ASSETS`, `world::Stub`'s Manifold calls)
  blocked tier 1, which compiles with empty assets and answers by name.
- **The `bridge(stage 7)` marks are now `bridge(stage 8)`**: the driver's session,
  disk and watch (still Manifold's, in `patina`, behind `ManifoldHost`), the Manifold
  ladder, the fuzz corpus and front end (its seeds write Manifold's words), the IR
  tests' front end (likewise), and the browser build. Each moves with Manifold or is
  rewritten on the toy at the cut; depth was already neutral. The language server
  stays Manifold's command (`patina lsp`); `patina-toy` has none yet.
- **`patina-cli` and `patina-toy` aren't in the game-word guard**: adding a crate
  means writing its row of the allowlist by hand (`spawn` once for the CLI's thread,
  five `component`s for the toy's API reads), which the guard's rules leave to the
  owner.

**Design calls for the next stages.**

- **Events on a generic host are heard after the run, FIFO**, by every handler of the
  event in (unit, handler) order, and what a handler raises joins the queue's end.
  Units are singletons, so "every hearer" is every handler in the mod.
- **A persisted var loads when its frame is made and saves after every run**,
  including after the run's handlers, through two members of the host's choosing,
  keyed `<unit>.<var>`. One type per host for now (`Store.get`'s option's payload).
- **A run's answer is a body's `int` when it gives one and can't fail**; else 0.
  The runner, not the module, decides when timers are due.
- **A host claims a project by its manifest**; `--host` overrides; a binary with one
  host needs neither. The core's command is `patina-toy` while the workspace builds
  Manifold's `patina` too; at the cut it can take the name `patina` in the core
  repository.

### Stage 8: the cut (2026-12-06)

After this stage the core repository (`patina-lang`) is the language, the toy host and
their tools, and cannot reach Manifold by any route: the Manifold layer lives in its
own repository, `patina-manifold` (`E:/manifold-worktrees/patina-manifold`, branch
`exp/agnostic-core`, one commit, fresh history, not pushed), which depends on the core
by git at the commit this stage cut.

**Built.**

- **What moved** (audit §5, as stages 1–7 left it): `crates/patina-manifold`; the
  Manifold command (`crates/patina`, still named `patina`: publish, install, the
  archive and the `.mod` packer, its session, disk and watch); the conformance ladder
  and decision proofs (`patina-corpus`); the browser build (`patina-web`);
  `tests/mods`, the conformance folders but `conformance/core`, `examples/`, `e2e/`,
  `design/`; Manifold's bench rows (`bench/patina`, `rust-guest`, `browser-calls`,
  `compile-tiers`, `results`, `run.sh`, `table.py`); `tools/oracle` with its baseline,
  `tools/release`, `tools/web` and the corpus and engine-link tools; the docs the
  Manifold tests check (`reference/`, `decisions.md`, `decision-proofs.md`,
  `ladder.md`, `limits.md`, `install.md`, `patina-1.0.md`, `performance*.md`,
  `engine-interface.md`, `host-api.md`) and the Manifold half of
  `compiler-architecture.md`. A doc went where the tests that check it went.
- **The tests that needed Manifold**, into new test-only crates of the Manifold
  repository: `crates/db-tests` (every patina-db integration test but
  `proofs_b_waits`, and the three reload unit tests that read Manifold's front end,
  as `reload_manifold.rs`), `crates/ir-tests` (20 IR test files whole, and the
  Manifold-only tests of 7 more, split per test: `lists_values`, `match_full`,
  `optional_chains`, `ranges`, `proofs_b_time`, `maps_values`, `variadics`),
  `crates/syntax-tests` (the auction, blocks, brushes, quests and tower syntax tests,
  `format_corpus`, and Manifold-corpus copies of the lossless, line-break and grammar
  guards), `crates/fuzz` (never-crash over Manifold's corpus, front end and backend);
  sema's `check.rs`, `review_items.rs` and grade unit tests and host's
  `manifold_bundle.rs` into `patina-manifold/tests`; the interpreter's scripted host
  and creature into `patina-manifold-interp`.
- **What stayed, rewritten where a bridge named Manifold.** patina-depth measures
  around a host's `Around` (the toy's `actor` / `on start`; Manifold's
  `component` / `on use` in `patina-manifold/tests/link_depth.rs`). patina-fuzz's
  corpus is `conformance/core` and the toy's scripts (`corpus::core()`), its
  campaign (`campaign::fuzz`) takes any corpus and stage, and its build and LSP
  stages use the toy's backend. The IR tests check on the toy's front end
  (`component` → `actor`). The syntax guards read the core's corpus. A new
  `patina-sema/tests/core_codes.rs` holds `CORE_CODES` to the codes the core's
  sources raise.
- **The binary.** The toy host's binary is `patina` (`cargo run -p patina-toy --bin
  patina`); Manifold's stays `patina` in its repository.
- **The guard.** patina-cli and patina-toy are in the game-word guard
  (`patina-cli.spawn = 1`, `patina-toy.old:component = 5`); patina-interp's counts
  fell with the scripted host (`predicted` 9 → 0, `server` 7 → 3).
- **Reading across the two repositories.** `patina_syntax::CORE_ROOT` is the core
  checkout a crate was built from (a path checkout, or cargo's checkout of the
  pinned commit). Manifold's error-catalogue test scans both repositories' sources
  (its index is byte-identical but for the generator's name), and its decision-proof
  checker looks for a proof's file in Manifold first, then the core; 1,634 proof
  paths into moved tests were rewritten to their new files, and `decision-proofs.md`
  is unchanged.
- **How Manifold depends on the core.** `Cargo.toml`'s workspace dependencies name
  the 13 core crates by `git = "https://github.com/Manifold-Game/patina-lang", rev`
  (so do `e2e/manifold` and `bench/rust-guest`, for the bench kernels);
  `tools/pin-core.sh <sha>` bumps every pin. `tools/link-core.sh <checkout>` writes
  `.cargo/config.toml` from the committed `.cargo/config.toml.example` (a `[patch]`
  of every core crate) and links the checkout at `core/` (a junction on Windows,
  never a copy), which `bench/run.sh` reads the neutral rows from; `--off` removes
  both. Cargo.lock records the git source.
- **READMEs.** The core's: Patina is a host-neutral language; the hosts are the
  toy, Manifold (a link) and your own (`hosts/toy/README.md`). Manifold's: the
  Manifold host for Patina. Both keep the working-name notice.

**Commits.** Core (`exp/agnostic-core`):

- cbf4f465 `core tests: depth, fuzz, IR and syntax run on the toy host`
- 5fddd4c3 `cut: the Manifold layer leaves for its own repository, patina-manifold`
- 290c4676 `docs: Patina is a host-neutral language; its hosts are the toy, Manifold and yours`
  (the commit patina-manifold pins)
- this entry

patina-manifold (`exp/agnostic-core`): a703601a `patina-manifold: the Manifold host
for Patina, moved from patina-lang at 4f3f04c1`.

**Proofs.**

1. In the core, `cargo tree -i patina-manifold --workspace`: "did not match any
   packages". `git grep` for `patina_manifold`, `patina-manifold` and `manifold.pta`
   finds only docs and comments naming the other repository (the READMEs,
   `compiler-architecture.md`, `fuzzing.md`, the relinked `grammar.md`, the bench
   rows' headers) and the dated records (`verification-2026-12-04.md`, the slice
   reports, the proposals).
2. Core `cargo test --workspace --no-fail-fast`: 426 passed, 0 failed, 0 ignored;
   `patina-toy`'s conformance runs every program on all three runners (interpreter,
   core module on wasmi, component on wasmtime) and passes.
3. patina-manifold, patched to the local core: `cargo test --workspace
   --no-fail-fast`: 2117 passed, 0 failed, 3 ignored. The oracle, with the Manifold `patina` built in the
   new repository (release, sha256 prefix 2b99e1b23677d2b5): "no difference in 261
   cases" against `baseline-207b5c6a.json`. Unpatched, at the pin, `cargo check
   --workspace --all-targets --locked` builds.
   Together 426 + 2117 = 2543 against stage 7's 2529: +14, every one a test that now
   exists on both sides or was split in two: `core_codes` (+1, new), Manifold's
   `fuzz/never_crash` (+5; the core keeps its 5 on the toy), Manifold-corpus copies
   of `corpus_lossless` (+1), `review_lossless` (+2), `review_linebreaks` (+2) and
   the grammar-corpus unit test (+1), the example-gizmo half of a format rule split
   into `format_example` (+1), and the engine half of depth's `every_stage` split
   into `link_depth` (+1). Nothing was lost: the `#[test]` count across both
   repositories (2545) is 4f3f04c1's (2531) plus these 14.
4. clippy `--workspace --all-targets -D warnings`, `cargo fmt --all`,
   `split_tests.py --check .` and `git diff --check`: clean in both repositories
   (Manifold's tracked `.patina/shapes.txt` files keep their trailing spaces, as
   before). Both carry `.github/workflows/unit-test-layout.yml`.

**Deferred, and why.**

- **The session, disk and watch stay in Manifold's `patina`**, not in
  `patina-cli`: a host-neutral session needs a host's folder layout through
  `HostFactory`, and the toy's command reads its project itself, so nothing in the
  core needed it yet. The `bridge(stage 8)` marks in the driver, ladder and browser
  build now say the code is Manifold's.
- **`patina-corpus` and `patina-web` moved whole**: with no generic session there is
  no neutral half to leave.
- **The reference, decisions and error catalogue are Manifold's for now**: they are
  written in Manifold's words and checked by Manifold's tests. They come back to the
  core when rewritten on the toy, as do the IR, sema and db tests in `ir-tests`,
  `db-tests` and `patina-manifold/tests`.
- **Interp leaks** (`front::ASSETS`, `world::Stub`'s Manifold conveniences) and
  `patina-host`'s `read_manifold_checkout` stay in the core; the guard counts them.
- **Depth on waiting shapes** is measured only to the build on the toy (it links
  only shapes that don't wait); Manifold's `link_depth` measures the link. The wasm
  depth probe was not re-run.
- **The e2e workspace** was repointed (git pins, the kernels through the core's
  `bench/`) but not built: it needs a linked engine checkout and its own run.

**Design calls.**

- **A host repository depends on the core by git and co-develops by `[patch]`**,
  with `tools/link-core.sh` and `tools/pin-core.sh`; a bump is the manifests and
  Cargo.lock in one commit.
- **Cross-repository checks read `patina_syntax::CORE_ROOT`**, never a sibling
  path.

### Stage 9: the Bevy host (2026-12-06)

Two parts:

- **9a** gave the core two general mechanisms that the toy did not need: one copy of a
  unit per host handle, and memory that stays bounded over a long run.
- **9b** built `patina-bevy` in `hosts/bevy`, its own Cargo workspace. Bevy apps use
  it to run Patina scripts as components on entities.

**Built: 9a, the core.**

- **Instances per handle (`guest.instances`).** A host names two functions:
  `load(unit, handle) -> option<list<u8>>` and `save(unit, handle, list<u8>)`. The
  entry then takes the handle: `run(entry, handle) -> s64`. A run proceeds in order:
  - It loads every attached unit's bytes for that handle.
  - A unit the handle doesn't carry (`none`) runs on a fresh copy, which is not
    saved and hears no events.
  - The run then saves each copy whose bytes changed.

  To attach a unit, the host keeps an empty list for it; to detach, it drops the list.
  `persist` together with `instances` is refused at load. The new
  `patina_link::state` encodes a unit's vars as bytes. The bytes start with a hash of
  the unit's var shape, and a mismatch starts the copy at its starting values. A var
  type that can't be kept is refused at link.
- **Bounded memory.** Frames are made fresh each run, and the heap is reset after
  every run.
  - A singleton host (the toy) keeps its units' vars as one blob in a kept region,
    which the heap goes around.
  - An instance host keeps the vars in the host's bytes.

  Two tests run a handler 100,000 times and check that memory is the same as after
  warm-up: `patina-toy/tests/memory.rs` on the toy, and `generic_instances.rs` on
  wasmi.
- **Waits and tasks** stay out of scope (see "Deferred").

**Built: 9b, `patina-bevy`.**

- **The bundle** has three parts:
  - `wit/bevy.wit` (`patina:bevy@0.1.0`): transform, entities, time, keyboard, log
    and instances.
  - `host.json`, whose `surface` defines:
    - the kind `script`, attached, with the receiver `entity` as the carrier;
    - the handler form `update`, every tick;
    - a `vec3` flat layout, a vector whose axes are distances;
    - `Entity` as the carrier handle;
    - the unit directions `.east/.west/.up/.down/.south/.north` as inline
      directions.
  - `bevy.pta`, which declares the members:
    - `Entity`: translation, rotation, scale and their setters, translate,
      rotate_x/y/z and despawn;
    - `world.spawn(script:, at:)`;
    - `time.delta/.elapsed`;
    - `keys.pressed/just_pressed`;
    - `log.info/warn`;
    - the host event `spawn`.
- **Three WIT shapes in the core ABI**, which every generic host now gets:
  - the carrier as `u64`/`s64`;
  - a quantity as `f32`/`f64` in its SI unit;
  - a flat-layout host type, such as a vector, as a WIT `record` of as many fields.

  `generic_shapes.rs` runs them on wasmi.
- **The plugin.**
  - **Compiling.** `compile(&[(name, text)])` returns a `Compiled` or every error as
    `file:line:col CODE message`.
  - **The plugin.** `PatinaPlugin::new(compiled)` loads the component through
    wasmtime 48 and adds an exclusive system on `Update`, in `PatinaSet`.
  - **Attaching.** `Script::new("Spinner")` attaches a script, and each entity's vars
    live in its `Script`. The system runs `on spawn` once, then `on update`, for each
    entity.
  - **Host calls** reach the world through a pointer that is lent only for the length
    of a call.
  - **Faults.** A handler that faults or spends its fuel budget (`with_fuel`, default
    ten million) is logged. Its vars are kept as they were, the instance is
    re-made, and the other scripts go on.
- **Proofs.** `tests/headless.rs` runs `MinimalPlugins` with a manual 100 ms step and
  checks six things:
  - a Spinner turns by `90deg/s * elapsed` about +Y;
  - a Mover slides east at 2 m/s and despawns past 5 m;
  - two Countdowns attached a frame apart despawn a frame apart, so each has its own
    vars;
  - a script spawns an entity running another script;
  - the arrow keys steer;
  - a handler that never ends is stopped each frame, its vars undone, while a Spinner
    beside it misses no frame.

  `tests/compile.rs` checks that the bundle loads and the examples compile.
  `examples/spinning.rs` is a windowed scene behind the `window` feature. It passes
  clippy but was never run.
- **READMEs.**
  - `hosts/bevy/README.md` is for Bevy developers. It covers a quick start, writing a
    script component, adding a host member (with a worked example across the four
    places) and what isn't supported.
  - `hosts/toy/README.md` gained the three new WIT shapes, a section on instances, and
    one on running for a long time: memory, faults, and fuel under wasmtime.

**Commits.** Core (`exp/agnostic-core`):

- 93404901 `generic backend: a unit's state kept as bytes between runs, the heap reset
  after each, and instances per host handle` (9a)
- the 9b commit, which carries this entry

patina-manifold: unchanged.

**Proofs.**

1. Core `cargo test --workspace`: 432 passed, 0 failed, 0 ignored. That is stage 8's
   426 plus 4 instance tests, 1 memory test and 1 shape test. `patina-toy`'s
   conformance passes on all three runners.
2. `hosts/bevy` `cargo test`: 7 passed (1 compile test and 6 headless), with no
   window.
3. clippy `--all-targets -D warnings`, `cargo fmt --all`, `split_tests.py --check .`
   and `git diff --check` are clean. The core was checked with `--workspace`, and
   `hosts/bevy` both with and without `--features window`. No new file is over 1,000
   lines; the largest is `keep.rs` at 318.
4. The Manifold oracle, with Manifold's `patina` built against this core (release,
   linked by `tools/link-core.sh`, then `--off`): "no difference in 261 cases"
   against `baseline-207b5c6a.json`. patina-manifold does not name the changed APIs
   (`abi::shape`, `generic`, `state`), so its tests were not re-run.

**Deferred, and why.**

- **Bevy 0.20.** The current release, 0.20.1, needs Rust 1.97, and the core pins
  1.96. 0.19.1 is pinned, and the bump comes with the toolchain.
- **Waits and tasks.** A task needs a host that wakes it, plus state that outlives
  the run: a wake list per handle. That is not cheap, so a script that waits is
  still refused at link.
- **Another entity's script.** Reading or calling another entity's script vars and
  functions needs cross-handle frames: a load of another handle's unit inside a run.
  The 9a mechanism could carry it, but the lowering of a call on a held entity's
  script does not exist yet.
- **One script per entity.** `Script` holds one name. Several scripts per entity
  means a component per script, or a list.
- **Settable host properties.** `entity.translation = v` needs the core to lower an
  assignment to a host property as its setter. The setters are explicit for now.
- **Narrower loads.** A run loads every attached unit's bytes. Loading only the
  units a body touches is an optimisation for hosts with many units per handle.
- **Migrating state.** A changed var shape discards the copy. Matching vars by name
  would keep the rest.
- **Hot reload, script-declared components, reflection, schedules beyond `Update`,
  resources and events.** These are the larger plugin the plan above describes. This
  stage's job was the mechanism and a small surface that a Bevy developer can read in
  one sitting.

**Design calls.**

- **Scripts compile at startup, not in a build script.** The compiler is a library, a
  game's scripts compile in milliseconds, and an edited script needs no rebuild. A
  game that ships its scripts already built calls `compile` in a build script and
  uses `Compiled::from_parts`.
- **Script components on entities (`Script::new`), not components that scripts
  declare.** The host stays four files plus a small crate. A script's state is
  opaque bytes on its entity: despawning the entity removes the state with it, and
  saving the world saves the state.
- **The host owns instance state.** The heap resets after every run, which bounds
  memory by construction. A fault saves nothing, so re-making a wasmtime instance
  after a trap loses nothing.
- **The carrier crosses as its bits.** A Bevy `Entity` is `to_bits`, and an entity
  that has gone reads as the identity transform and ignores writes, so a stale handle
  is harmless.
- **Fuel, not epochs.** The budget is deterministic and per handler, so a test can
  prove a runaway is stopped.

### Stage 5c: the checker's game rules leave the core, part 1 (2026-12-07)

Run after stage 9, on the cut repositories: the core is `patina-lang`, and Manifold's
layer (its dialect, backend and tests) is `patina-manifold`, co-developed through
`tools/link-core.sh` and pinned with `tools/pin-core.sh`.

**Built: the mechanism.**

- **The dialect is asked first.** `Query::Member { receiver, name, call, range }` is
  asked right after the core's non-game receiver checks (a mod-qualified component, a
  carried member, an error type) and before every rule of the core's own; an answer
  is the member's whole expression (`MemberOf::Dialect`). The old late question, for a
  member the host gives no type, is now `Query::Missing { receiver, name, called }`.
- **A place hook.** `Dialect::place(cx, base, field, range) -> PlaceAnswer` is asked
  for every `base.field = …` before the core's place rules: `Pass`, `Refused` (said
  why), or `Place { place: HostPlace, name }`. `Place::Host(HostPlace { read, write,
  key, ty })` replaces `Place::BlockProp`; `HostPlace` is `Copy` (its key interned, as
  types' names are), and the IR lowers its read and write as the two nodes with the
  key as their one fixed value.
- **Host nodes carry what the core asks of them.** `HostExpr` gained fixed values
  (`imm: Vec<HostImm>`, text or whole numbers); `HostNode.shown` is optional (`None`
  says "…"); `HostNode.reads` names what of the host a node reads, which effects and
  purity publish ("changes its block") in place of the block arms. `NodeLowering`
  gained `Op` (an `Inst::HostOp` named by the node, its fixed values as the op's) and
  `Call { carrier_at }` (a call of the function the first fixed value names, the run's
  handle and id inserted at `carrier_at` when given).
- **Two more hooks.** `Dialect::describe` says what an editor's hover shows of a host
  node (the LSP asks it in place of its block-property arms; the signature builders
  moved from the LSP to `patina_sema::blocks::{prop_sig, prop_of_sig}`).
  `Dialect::list_named` names a list in P0726's message ("the roll") in place of the
  core's `LOOT_ROLL` target test in `check.rs` and `unique.rs`.

**Built: what moved to Manifold's dialect.** Each `Diagnostic::error` construction is
moved verbatim.

- `block_props.rs`: `block.stage` (`prop.get`), `soil.moisture` (`prop.of`), the
  `block.stage = …` place (`prop.set`), P0463, P0464, P0466, P0498 and P0850.
  `ExprKind::BlockProp`, `ExprKind::BlockOf` and `Place::BlockProp` are gone from the
  core, and so are `host_ops::PROP_GET/SET/OF` (the 5b bridge): `prop.*` are now the
  names of Manifold's nodes, which its glue rewrites as before.
- `held.rs`: `me.Wand` as a `held` node lowered `Call` to `patina.held.<c>`, P0883 and
  P0884; `held_item_name` (from `patina_ir::lower`) and `held_view` (from
  `patina_sema::check`) moved with it. `ExprKind::HeldItem` is gone.
- `LOOT_ROLL` is Manifold's (`forms::LOOT_ROLL`).
- `patina-host`'s `read_manifold_checkout`, `read_engine_content` and
  `ENGINE_CONTENT_DIR` are `patina_manifold::checkout::{read_bundle,
  read_engine_content, ENGINE_CONTENT_DIR}`; 30 callers repointed.
- The conserved unit's sema nodes are named for it: `ExprKind::ConservedVar`,
  `ExprKind::ConservedHeld` and `ConservedUse` (were `AmountVar`, `AmountHeld`,
  `AmountOp`); `Mint` keeps its name, which names no game.
- `CORE_CODES` lost P0463, P0464, P0466, P0498, P0850, P0883 and P0884; Manifold's
  `codes.in` gained them, and its error index now names `block_props.rs` as their
  source.

**Order, and why it is unchanged.** The dialect's member answer now comes before the
core's rules, where `me.Wand` and P0884 came late. Every core rule between the two
points was checked against the receivers they match: a narrowed value reaches only
`world.Waves` first (a value with a `carrier` member), which `held::member` defers to;
a struct's plain var reaches only its field lookup first, which `held::member` asks
for. The oracle confirms it.

**Verified.** Oracle, with the core linked: no difference in 261 cases, at the start,
after the block-property move, after the held item and the checkout move, and at the
end. Core `cargo test --workspace`: 432 passed, 0 failed (the toy's conformance on its
three tiers among them). `hosts/bevy`: 7 passed. Manifold `cargo test --workspace`:
2117 passed, 0 failed. Clippy `-D warnings`, `cargo fmt`, `split_tests.py --check` and
`git diff --check` clean in all three workspaces. No new file over 1,000 lines.

**Commits.** Core: the hooks and the moves out of the checker, IR and LSP; then
`patina-host` without the Manifold checkout reader; then this log. Manifold: the
dialect's `block_props` and `held` modules with their users, then `checkout`, pinned
to the core's last commit.

**Guard (game words / old names), before and after:** backend 9/4 and 9/4; cli 1/0
and 1/0; db 135/164 and **132**/164; host 14/0 and 14/0; interp 29/35 and 29/35; ir
123/89 and **90/85**; link 14/5 and 14/5; lsp 100/176 and **83**/176; sema 751/830 and
**622/819**; toy 0/5 and 0/5. The allow file is regenerated to these counts.

**Deferred, and why.**

- **The found-block nodes** (`ThingBlock`, `BlockAs`, `BlockCentre`, `BlockCell`) and
  **`ScriptCall`.** They are built by core features that stay (X5's queries over
  `Ty::FoundBlock`; Q1's `Script` dispatch in `data.rs`), and the core's access and
  upgrade rules read `ScriptCall` as "reaches anything". Moving the nodes alone would
  add node flags for one user each; they move with their features.
- **Fill waits and world edits** (`WORLD_FILL`, `WORLD_REPLACE`, `EDIT_REVERT`,
  `fill_wait`, P0824, `WaitKind::Fill`), **realm** (`names_realm` … `realm_call`) and
  **the editor's cell rules** (P0946 to P0948, with `Cx`'s cell, mask and drag
  state). Each is a few hundred lines tied to the checker's call and wait paths and
  its per-body fields; each needs a hook of its own (a wait kind, a receiver word, a
  per-call check) and its own oracle run. Next in line, in that order.
- **`Pat::Player`**: a pattern the IR lowers by kind in matches and suspension; it
  needs a host-pattern mechanism, not a builder move.
- **`surface_marks`** (item 3): not started.
- **Interp leaks**: `world::Stub` still answers the `prop.*` op names (now
  Manifold's) and `front::ASSETS` still names Manifold's asset kinds; as stage 5b
  said, they stay until the toy shows what its tests need.
- **Host entry names** (`patina.*`): unchanged; they wait for their nodes.
- **e2e/manifold** was repointed (one caller) but not built, as in earlier stages.

**Design calls the next stage must know.**

- A dialect answers a member early and wholly; when a core rule must win for some
  receivers, the dialect defers to it explicitly (as `held::member` does for
  `world.Waves`), so the order is visible in the host's code.
- A host place is two nodes and an interned key; anything that changes it says so
  through `HostNode.reads`.
- `NodeLowering::Call`'s callee is the node's first text value: a host names its
  functions per node without the core knowing the scheme.

### Stage 5c: the checker's game rules leave the core, part 2 (2026-12-07)

Run on the cut repositories as part 1 was, the core linked into Manifold with
`tools/link-core.sh` and pinned with `tools/pin-core.sh` at the end.

**Built, in order, each committed with an oracle run.**

1. **World edits are host jobs.** `WaitKind::Fill` is `WaitKind::Job(call)`: a host
   member the profile lowers as a `job`. A new hook, `Dialect::wait_for(cx,
   WaitFor)`, is asked for every `wait e` before the core reads `e` as an event;
   Manifold's `dialect::jobs` answers `wait world.fill/replace/revert(…)` (P0808 on a
   non-edit, P0889 for `undo:`), and the edits are profile host forms, so the call
   anywhere else is P0824 (`jobs::edit_form`). `BodyApi` gained `expr_handled`,
   `unhandled` and `wait_site`. The language server's job note is any `job` member's.
2. **Realm calls are a word call.** A call on a bare word asks the dialect first
   (`Query::WordCall { word, at, name, args, range, how }`); Manifold's `realm`
   answers `realm.report(player, …)` (P0208, P0228, P0905) through `BodyApi::remote_call`
   and `missing`. `Callee::Realm` and the core's realm functions are gone.
3. **The editor's cell rules.** A new hook, `Dialect::host_call(cx, HostCallStep)`,
   is asked before a host member's arguments are checked (`Before`) and after
   (`Checked`), and may refuse the call. Manifold's `dialect::calls` holds P0476,
   P0515, P0946, P0947, P0948 and P0952, with the brush fix and drag state in its
   `BodyState` (`cell`, `mask`, `cell_at`, `drag_refused`, `brush_fix`); `Cx` lost
   them. `BodyApi` gained `quiet`/`set_quiet`.
4. **`Pat::Player` is `Pat::Narrowed`.** The profile names the entry that narrows a
   carrier (`types.narrow`, which goes with a `narrowed` handle); the IR and the
   interpreter call it by that name (`patina_ir::PLAYER_OF` is gone).
5. **Surface marks.** The profile declares them (`marks`: word, `on: "fn"`,
   `breaking`); the dialect gives the mod's functions' marks (`ModOutputs::marks`, by
   unit and function), which the interface writes after each `pub fn` line. A
   dependency's `FnSig::marks` are read back from the line its name is on
   (`interface::line_at`, `line_marks`); the grade compares a line's code and its
   declared marks, a lost breaking mark breaking. `Predictable` moved to Manifold
   (`dialect::marks`), and `LinkInput::marks` replaced `LinkInput::predictable`.
   Gone: `ModOutputs::predictable`, `predictable_mark`, `marked`, the uncalled
   `surface_marks` hook, `SurfaceItem` and `Mark`.
6. **Interpreter leaks and entry names.** A job's lowering names its end
   (`"done"`, the reader of the event that woke the call, and `"event"`), so
   `FILL_DONE` and `FILL_EVENT` are Manifold's (`fill.rs`); the tool section names
   its entries (`"named"`, `"random"`), so `BRUSH_NAMED` and `BRUSH_RANDOM` are
   Manifold's (`brushes.rs`) and the core keeps `TOOL_NO_TYPE`. The interpreter's
   `Stub` answers no host's ops: a test's `Stub::ops` hook does (Manifold's tests
   give `block_props` for `prop.*`), and its conserved cells are `ConservedCells`
   (`Stub::conserved`). `front::ASSETS` is gone: `Front::with_assets` gives the
   assets a script may name.
7. **The guard** is lowered to the counts found, and its docs give each of
   `patina-sema`'s remaining entries its reason.

Each `Diagnostic::error` construction moved verbatim. Manifold's `codes.in` gained
P0228, P0476, P0515, P0824, P0889, P0946, P0947, P0948 and P0952 (`borrowed.in`
P0208, P0808 and P0905), and its error index is regenerated.

**Verified.** Oracle, with the core linked: no difference in 261 cases after each of
items 1 to 6. Core `cargo test --workspace`: 434 passed, 0 failed (432 and two new
profile tests, the toy's conformance on its three tiers among them); `hosts/bevy`: 7
passed.
Manifold `cargo test --workspace`: 2117 passed, 0 failed, after items 5 and 6.
Clippy `-D warnings`, `cargo fmt`, `split_tests.py --check` and `git diff --check`
clean in the three workspaces. No new file over 1,000 lines.

**Guard (game words / old names), before and after:** backend 9/4 and 9/4; cli 1/0
and 1/0; db 132/164 and 132/164; host 14/0 and 14/0; interp 29/35 and **21**/35; ir
90/85 and **84**/85; link 14/5 and 14/5; lsp 83/176 and 83/176; sema 622/819 and
**570/796**; toy 0/5 and 0/5.

**Deferred, and why.**

- **Unit marks** (`viewers_vars`, `block_key`, with `block_head`) and
  `internal_fns`: the interface's remaining text readers. They are marks on a unit
  (a var's audience, a block's type key) or the core's own (`// internal`), read by
  holder name; they want `MarkOn::Unit` and a unit's range on the surface, which the
  item pass doesn't keep for a dependency's units yet.
- **Entry names with a game word**: `patina.map.find_player` (a map keyed by the
  narrowed handle) and `patina.task.player_again`. They are the core runtime's own
  functions, and their names are in every built module: renaming them changes the
  oracle's builds, so it waits for a baseline re-cut. The other `patina.*` names are
  the core runtime's ABI and name no game.
- **`editor.rs`** (the editor side's call table) and the side and audience words
  (`client`, `server`, `sync`, `predicted`): they become the profile's side tables;
  the guard's docs give each remaining sema entry's reason.
- **The found-block nodes** and **`ScriptCall`** stay, as part 1 said.

**Design calls the next stage must know.**

- A dialect hook that may refuse a call (`host_call`) returns a `Verdict`; the core
  turns a refusal into an error expression, so the dialect never builds the core's
  THIR for a refused call.
- A job's lowering is whole in the profile (`job`, `receiver`, `done`, `event`): a
  host adds a waited job with no core change.
- A surface mark is a word on a line, read back by the line its item's name is on;
  the core knows no mark's meaning, only whether losing it breaks.

### Stage 10: waits and tasks on generic hosts (2026-12-07)

The design is the section "Paused calls on a generic host (stage 10)" above,
committed before the code. What was built follows it; where the code taught
something, the difference is below.

**Built.**

1. **The host's words** (`patina-host`). `guest.tasks` (`resume`, `wake`, `rate`,
   `cancel`) and `guest.snapshot` (`save`, `load`) parse into `GuestTasks` and
   `GuestSnapshot`; the generic backend checks each against the world when the host
   loads (`generic::tasks_load`): `resume` is `func(now: s64)` (`func(handle: u64, now:
   s64)` on a host of instances), `wake` the same shape, `cancel` a prelude member
   `host fn Task.cancel()`, `save-state` `func() -> list<u8>` and `load-state`
   `func(state: list<u8>)`. A snapshot on a host of instances is refused (the host
   already holds the bytes).
2. **Paused calls in the generic backend** (`patina-link`, `generic::paused`). The
   core task runtime (`patina_link::tasks`) runs over one state block per resumed
   call, as on Manifold. Around it: a table of the run's tasks (id, wake, unit,
   every, cancelled, fresh, frames), filled from each unit's state when a run or a
   resume starts and written back after the unit's vars when it ends
   (`paused::section`: a count of starts, then each task and its frames, each frame
   its function, site, layout and bytes, checked against the mod's sites on the way
   in). The backend defines the core's `START_TASK` entry that `start` calls, the
   cancel member is rewritten to the backend's own cancel, and `resume` runs the
   pass. A mod with no code that waits keeps stage 9a's format and exports a
   `resume` that does nothing.
3. **The toy host** (`hosts/toy`, `patina-toy`). Ten ticks a second; the runner
   resumes after each tick's bodies when the wake has come, and `// run: reload N`
   saves, re-instantiates and loads after tick N. The interpreter tier resumes the
   world's tasks the way the pass does (due set first, in start order, T5 release),
   and keeps its world on a reload (it has no instance to save; tiers 2 and 3 do).
   Four conformance cases: `wait_time`, `wait_first` (with `wait until`), `tasks`
   (start, cancel, a waiting timer), `wait_reload` (locals across two reloads).
4. **The Bevy host** (`hosts/bevy`). Milliseconds of `Time::elapsed`; each entity's
   `Script` keeps its wake beside its state, and after a frame's handlers the plugin
   resumes every entity whose wake has come. Headless tests: a script that waits a
   second and despawns, two entities pulsing on their own clocks until cancelled; a
   test compiles the README's waiting example.

**Differences from the design.**

- `load-state` tells the host the loaded state's wake: it runs an empty run after
  the load (the state read in, nothing run, the wake told even if unchanged), so a
  host that loads a save doesn't have to guess when to resume.
- A paused call dropped when the state is read (its code moved) was one the host
  was told of, so that run's end tells the host its wake again, changed or not.
- The refusal of a wait a generic host can't wake names the reason first (an
  event's wait also calls `patina.event.take.*`, which sorted before the task
  runtime's names); it is still reported as P0990, like every link refusal of the
  generic backend (below).
- `patina_ir::lower::SPAWN` is `START_TASK`, the core's word for it; `SPAWN` stays
  as a bridge for Manifold's backend (`// bridge(stage 10)`), so the game-word guard
  counts nothing new in `patina-link`. `patina_sema` re-exports `timer_body_name`
  and `timer_task_var`.

**Commits.**

Core (`exp/agnostic-core`):

- 15aba266 `proposal: paused calls on a generic host, the stage 10 design`
- 9f43778a ``generic backend: paused calls kept in a unit's state, resumed by the
  host's `resume` ``
- 4d2588e1 `toy host: resume paused calls each tick; wait, wait first, tasks and a
  reload on three tiers`
- 2767daa4 ``bevy host: paused calls resume on later frames by Bevy's `Time` ``
- 85f534f7 ``generic backend: a paused call whose code moved tells the host again; the
  core names a task's start `START_TASK` ``
- this log.

Manifold (`exp/agnostic-core`): a648412 `Pin the core at 85f534f7 (stage 10)`. The
commit is not pushed, so `Cargo.lock`'s rev lines were edited by hand.

**Verified.**

- Oracle, with the core linked into Manifold at 85f534f7: no difference in 261
  cases.
- Core `cargo test --workspace`: 443 passed, 0 failed at 2767daa4 (434 before the
  stage); 85f534f7 adds one test, and `patina-link`, `patina-toy` and the game-word
  guard pass at it (444). New: `patina-link`'s `generic_tasks` (7) and
  `generic_instance_tasks` (3), the toy's four conformance cases on all three tiers.
- `hosts/bevy`: 10 passed, 0 failed (7 before; two headless, one README).
- Manifold `cargo test --workspace` with the core linked: 2117 passed, 0 failed.
- Clippy `-D warnings` on the touched crates (and `hosts/bevy`), `cargo fmt`,
  `split_tests.py --check` and `git diff --check` clean. No new file over 1,000 lines
  (the largest new one, `generic/paused/mod.rs`, is 670).

**Deferred, and why.**

- **Waits on events, changes and signals** on a generic host: each wake is a
  host's (Manifold's `pause-on`, watches, signals). A generic host would need an
  event queue the module keeps per handle and a way to say a change happened; the
  link refuses them with the reason.
- **Link refusals read as P0990, "a compiler bug".** `patina-db` wraps any link
  error so; a refusal by the host's description (no `guest.tasks`, an event wait,
  `print` with no `guest.print`) deserves its own code and a range. That changes a
  message Manifold's oracle records for its own link errors, so it waits for a stage
  that re-cuts the baseline or gives link errors codes.
- **A resumed call that faults** traps the whole resume, so nothing it changed is
  kept, and the call stays paused at the same place. The Bevy plugin stops resuming
  that entity (its wake set to -1) rather than fault every frame; the toy ends the
  run. Dropping only the faulted call needs the module to catch the fault, which
  wasm can't yet; a task-local fault path (as Manifold's engine has) would.
- **The interpreter tier's reload** keeps its world; making a fresh `World` from
  saved memory wants `World` to give out and take its machine's state, which is
  more than this stage needed.
- **`SPAWN`'s bridge** goes when Manifold's backend names `START_TASK`.

**Design calls the next stage must know.**

- Paused calls live in the unit's state bytes, after the vars, on every generic
  host. The host only keeps one wake per handle and calls `resume`; it never sees a
  task.
- `wake` is told only when the earliest wake changes, after `load-state`, and when
  reading the state dropped a paused call; a host
  keeps the last value. `0` means "at your next resume" (just started, cancelled, or
  `wait until`).
- A started call runs at the next resume, never inside the run that started it;
  tasks started or cancelled during a pass wait for the next one.
- Task ids are the unit's name hash in the high 32 bits and the unit's count of
  starts in the low; they survive a save and never repeat on a handle.

### Stage 11: documentation for readers outside Manifold (2026-12-07)

**Built.**

1. **The language reference** (`docs/reference/`), for any host: lexical structure,
   types, items, statements, expressions, failure, events, waits and tasks, unique
   values, modules, and how a host's words appear in code (`host-words.md`). It is
   Manifold's reference with Manifold taken out, in plain words. Every example (56 on
   the prose pages) is a whole script built on the toy host by
   `crates/patina-toy/tests/reference.rs`, ported from Manifold's reference test; a
   fence's `fails=`/`warns=` says which mistake it shows.
2. **The core's error catalogue** (`docs/reference/errors/`, pages p01 to p09b, and a
   generated index). Every code the core crates raise, 276, has an entry: 182 with a
   toy example that gives it first, and 94 marked "No toy example" with the reason. The
   test checks that the codes it finds raised in the core equal `CORE_CODES`, that each
   has an entry, that each entry shows its mistake or says why not, and that the index
   is current (`PATINA_REGEN_REFERENCE=1` rewrites it). No code number changed.
3. **`docs/hosts.md`, "Writing a host"**: the three layers (bundle, `Dialect`,
   `HostBackend`), the `host.json` sections with a table of every `surface` field,
   the `guest` section, choosing words and who owns a word, instances, paused calls,
   memory, and what the generic backend can't do yet. It links the toy and Bevy
   READMEs.
4. **README**: a toy `Counter` and Bevy's `Spinner`, links to the reference, the error
   catalogue, hosts, conformance and `llms.txt`; the working-name notice stays.
   **`llms.txt`** (265 lines) claims only what a test proves; its `Shop` example
   compiles on the toy.
5. **Manifold's side**: its error catalogue keeps the 127 codes Manifold raises (its
   own and the core codes it borrows); p01 is gone, and each page's head links the
   core's catalogue. Its index lists every code, linking a core-only code to the
   core's page. Its reference test reads both catalogues: a code of Manifold's must be
   explained here, any other in the core's. Its prose pages keep Manifold's words
   (kinds, components and blocks, `sync`, things, entities and players, the clocks,
   the text catalogue, randomness, waits in the engine) and drop the sections the core
   page covers (comments, numbers, optionals, ranges, structs, enums, closures and the
   like), each page leading with a link to its core page.

**Commits.**

Core (`exp/agnostic-core`):

- 3d16e461 `reference: the core's error catalogue on the toy host, and the test that
  compiles the reference`
- b84bef05 `reference: the language reference for any host, every example built on
  the toy host`
- 885c482a `docs: writing a host, from nothing to scripts running`
- 6bc43742 `README and llms.txt: Patina for readers outside Manifold`
- this log.

Manifold (`exp/agnostic-core`): ba6d31e `Reference: Manifold's own words, linking the core's
  language reference (stage 11)`, which also pins the core at 6bc43742. The commit is
  not pushed, so `Cargo.lock`'s rev lines were edited by hand.

**Verified.**

- Core `cargo test --workspace`: 448 passed, 0 failed (444 before; the four
  new tests are the toy's reference test).
- Manifold `cargo test --workspace` with the core linked: 2117 passed, 0
  failed. Its reference test passes against both catalogues.
- No compiler code changed (docs and tests only), so the oracle wasn't re-run.
- Every relative link and anchor in both repos' Markdown resolves, and every link
  from Manifold into the core's reference names a heading that exists.
- Clippy `-D warnings` on `patina-toy`, `cargo fmt`, `split_tests.py --check` and
  `git diff --check` clean. No new file over 1,000 lines (the largest, `hosts.md`, is
  412).

**Deferred, and why.**

- **94 core codes have no toy example.** Most are rules no data-only host reaches
  (a host's handler forms, contexts or types the toy doesn't declare), compiler
  invariants, or link refusals; each entry says which. A richer test host would show
  some of them.
- **What the generic backend refuses at link** shows as P0990 (stage 10's deferral);
  the reference and `hosts.md` name each limit: waits on events, changes or signals,
  `random`, conserved amounts, calls into another mod's code, keeping unique values
  in vars or maps, and `upgrade`/`old`.
- **Core messages that still say "component"** on the toy (P0210, P0407, among
  others) read oddly for a host whose unit is an actor; they change Manifold's
  recorded messages, so they wait for an oracle re-cut.
- **Two `on start` handlers in one actor** give no error on the toy; the reference
  doesn't claim either way.
- **Manifold's catalogue pages p04 (1,472 lines) and p08 (2,144)** are still over
  1,000 lines; they are older files, trimmed by this stage, not new.
- **Manifold's prose pages** still say some of what the core says inside sections
  that also carry Manifold's rules (lists, maps, `if`, loops, waits); splitting those
  sentences out is a later pass.

**Design calls the next stage must know.**

- The core reference is built only on the toy host. A page about a host's words
  (`host-words.md`) uses the toy's; a host's own reference covers its words and links
  the core's pages for the language.
- A code belongs to one catalogue: the core's for every code the core crates raise,
  a host's for its own. A host's catalogue may also explain a core code it raises in
  its own situations (Manifold's borrowed codes); its index links every other code to
  the core's page. Code numbers never move.
- Core docs link to Manifold only as one host among three; Manifold's docs link the
  core by `https://github.com/Manifold-Game/patina-lang/blob/HEAD/docs/…` URLs.

### e2e run (2026-12-07)

The first run of Manifold's engine end-to-end suite (`e2e/manifold`) since the split
began: Manifold `exp/agnostic-core` at 5558903 (core pinned at 6bc43742), engine
`hit-region` at 71884f387, base `base-combined-r2` at 6d9a7c5 (`PATINA_MANIFOLD_BASE`),
and Enki at 936e588 (Enki `next` before its engine pin moved to the 0.2 line; it pins
engine d555770, an ancestor of 71884f387), in a new worktree on E: with the
engine-local patch written into it. Command, from `e2e/manifold`, under the lease and
bellows: `MANIFOLD_MUTE=1 MANIFOLD_HOME=<fresh> CARGO_TARGET_DIR=<outside> cargo test
--profile test-fast --no-fail-fast` (the suite's profile, as the slice-16 report ran it).

**What it took to build.** Two changes in Manifold, one commit (122e1b2, `e2e/manifold:
build against the split core (lock resolved, three callers repointed)`):

- The lock still recorded the patina crates as path packages after the repointing, so
  `--locked` refused. It was re-resolved offline; only patina entries changed (git
  sources, and `patina-backend`, `patina-cli`, `patina-link` added). Engine and Enki
  entries are unchanged.
- Three test callers still read the pre-split backend's fields, and the suite didn't
  compile: the support's release read `backend.resolved.version` (now
  `backend.bundle().description.contract_version`, as the driver's `publish` reads it);
  crossmod called `reads_callers()` on the `dyn HostBackend` (now through
  `patina_manifold::Backend::of`); and the refused-call proof's host returned
  `Arc<Backend>` and flipped members in `description.kinds` (now `Arc<dyn HostBackend>`
  and `description.types`; `patina-backend` is a dev-dependency for the trait). These
  are API moves of the split in test code, not behaviour.

**Result.** 168 test binaries. The first run: 534 passed, 13 failed, 42 ignored (the
release gates and decided `#[ignore]`s). Twelve failures were setup, not the compiler:
the brush tests (`brushes`, `proofs_r7_d_editor`) need Enki's `.cargo/config.toml` to
point its engine dependencies at the linked engine (`scripts/engine-local-patch.py
--write`); with it, both passed (9 of 9, 4 of 4). The full run again: **544 passed, 3
failed, 42 ignored**, the three all in `magpie`.

**Failures, classified.**

- `magpie`: `a_scripted_brain_replays_the_same`, `stopped_at_its_wait`,
  `an_unload_stops_the_task` (and in other runs `while_it_carries_one_the_steals_other_
  targets_are_no_candidates`). **Pre-existing, flaky.** Each is the rig's `until` giving
  up at 1,200 ticks ("the nugget is in the nest", "the hide waits") with no script
  problem. The set changes from run to run and is larger when the binary's tests run in
  parallel. On the pre-split compiler (207b5c6a, same engine, base and Enki) the
  binary failed three of these too. Run alone and interleaved, six runs each, the
  replay test failed twice on each compiler. The magpie mod folder the driver builds
  (component, contract, catalogue, data) hashed identical on both compilers in three
  runs each, and the resolved dependency features of the two e2e workspaces are
  identical but for the new patina crates, so the variance is the engine's, not the
  build's.

**No regressions.** No compiler code changed, so the oracle wasn't re-run (stage 11's
zero-diff stands).

**Not run.** The release gates (`release-gates.sh`, at release, pinned) and the
browser tests that need `e2e/browser/build-bundle.sh` and Node; the suite `#[ignore]`s
them.

**After.** The engine and Enki links were removed, the pre-split and Enki worktrees
removed, and the build targets deleted.

### Stage 12: the oracle re-cut (2026-12-07)

The stage that changes Manifold's recorded output on purpose. Stages 5c, 10 and 11
deferred each change below "until an oracle re-cut"; each was made and reviewed, the
oracle was captured after each step to attribute its differences, and a new baseline
was recorded.

**Built.**

1. **Readable link refusals (P0980 to P0988).** A data-only host's link refused what
   `GenericBackend` can't carry with P0990, "compiler bug". The backend now says what
   it can't carry (`patina_sema::limits::Limits`: a set of `Lack`s and what persisted
   vars it keeps), in the prelude it gives the checker (`HostPrelude::limits`, filled
   by `generic::load`; part of the db's host key). The checker refuses each where the
   script writes it, with its own code: P0980 code that pauses on a host that resumes
   nothing, at the `wait`; P0981 a wait on an event, at the event (help: hear it in a
   handler that sets a var, and `wait until` the var); P0982 `random`; P0983 a
   conserved type, at its declaration; P0984 a call into another mod, or onto another
   carrier's unit; P0985 a var that would keep a unique value (or anything else the
   host can't keep between runs), at the var; P0986 an `upgrade`, at its keyword;
   P0987 a persisted var on a host with no store, or of a type its store doesn't keep,
   naming the profile's persist word; P0988 `print` on a host with no `guest.print`.
   The rule: **a use the host can't carry is refused once it is otherwise right**, so a
   script's own mistake is said first (P0215, P0231, P0955, P0960 to P0967 keep their
   catalogue examples). `kept_between_runs` moved from the link into
   `patina_sema::limits`, so the checker and the link judge a var by one function. The
   link's own refusals stay as a second line (P0990 is now only for a case the checker
   missed, a compiler bug). The toy's front end takes the backend's limits, and checks
   `upgrade` bodies as the build does, so a mistake case gives the same first error on
   every tier. The IR and fuzz tests' front end lowers the core's constructs without
   the toy link's limits. New: the catalogue's P0980 to P0988 (toy examples for P0981,
   P0982, P0984, P0985, P0986, P0987; P0980, P0983 and P0988 say why there is none),
   five toy mistakes (`event_wait`, `random_undrawn`, `sole_kept`, `upgrade_unsaved`,
   `saved_text`) and `crates/patina-link/tests/generic_limits.rs`; `docs/hosts.md`
   and the reference name the codes.
2. **Core messages in the host's words.** P0210, P0407 and the other core messages
   that called a unit "component" fill the noun from the profile: the host's noun for
   a unit (`Words::noun("holder")`: `actor` on the toy, `component` on Manifold), or,
   where the message is about one unit, that unit's kind word (`UnitSig::noun`), so a
   Manifold block's var reads "a block var". Wording that read wrong on any kind drops
   the noun: "this var can't be …", an upgrade "sets its own vars", a variadic
   parameter belongs to "a function of one of the mod's own types". `clash_error`
   takes its article from the noun. Two toy mistakes hold the toy's words
   (`needs_unknown`: "there is no actor `Dor`"; `held_not_optional`: "an actor var
   keeps a `Hill` as `Hill?`"). Left in Manifold's words, because no other host
   reaches them: the block rules (`blocks.rs`), the hot-reload refusals of
   `patina-db/src/reload.rs` (Manifold's parts and engine), and messages about
   Manifold's own features (`sync`, items, cues, realms, `world.Waves`).
3. **Host-neutral entry names.** `patina.map.find_player`, `patina.map.index_player`
   and `patina.task.player_again` became `patina.map.find_narrowed`,
   `patina.map.index_narrowed` and `patina.task.narrowed_again` (`FIND_NARROWED`,
   `INDEX_NARROWED`, `task_rt::NARROWED_AGAIN`; `maps::Kind::Narrowed`). The engine
   (`hit-region`, 71884f387) names none of them: the IR calls them and Manifold's glue
   builds them inside the module. `patina.host.find_player` is Manifold's own and
   stays.
4. **Two `on start` handlers in one unit** are no mistake: `decisions.md` makes
   `on start` a timer the compiler builds, and timers written alike are each their own
   ("which one, when two are alike"). Both run, in the order written; the reference
   (`events.md`) says so and the conformance program `start_twice` holds it.

**The re-cut, classified.** Captured after each step against the stage's start (core
db64779f linked, which matched `baseline-207b5c6a.json` exactly):

| Step | Cases differing | Cause |
|---|---|---|
| 1, limits | 0 | Manifold's backend declares no limits, so nothing new is refused |
| 3, entry names | 45 | every one a `*.component.wasm` 2 bytes longer, nothing else: the name section's `patina.task.player_again` became `patina.task.narrowed_again` (+2). Checked by printing `patina-kept` and `patina-crops` from both compilers: the only lines that differ are that function's name and its calls |
| 2, words | 0 | Manifold's noun for a unit is `component`, so its messages read as before; the messages that changed for Manifold (the list below) occur in none of the 261 cases |

Against `baseline-207b5c6a.json` the same 45 cases differ, for the same cause, and
nothing else. No difference is unexplained. The new baseline,
`tools/oracle/baseline-4311470b.json` in Manifold (captured with the CLI built on core
4311470b, the last compiler commit), compares zero-diff; the README points at it, and
`baseline-207b5c6a.json` stays.

**Manifold's message tests, updated by hand** (each read for its intent; the
assertion still holds what it was written for):

- `db-tests/tests/fields.rs`: P0966's help, "… sets its own vars";
- `db-tests/tests/list_settings.rs`: P0407, "this var can't be a [Item] in this
  compiler yet";
- `db-tests/tests/tags_and_cues.rs`: P0407, "this var can't be a Cue?: a cue is the
  machine's that played it";
- `db-tests/tests/proofs_b_refusals.rs` and `ir-tests/tests/variadics.rs` (three
  lines): P0319, "only a function of one of the mod's own types takes any number of
  values";
- `db-tests/tests/tower_backend.rs`, `db-tests/tests/run_player.rs`,
  `ir-tests/tests/auction_lower.rs`: the renamed entry, and Manifold's own uses of
  `task_rt::NARROWED_AGAIN` (`blocks.rs`, `calling.rs`, `lib.rs`, `requests.rs`,
  `screens.rs`, `tasks.rs`, `world.rs`);
- the byte pins, `patina/tests/creatures_unchanged.rs` (towers 72,497 to 72,499,
  auction 47,326 to 47,328; shipped bytes unchanged) and
  `db-tests/tests/rung10_bytes.rs` (towers 72,418 to 72,420): the rename's two bytes,
  each with a dated note;
- Manifold's error index (`docs/reference/errors/README.md`, regenerated: the nine new
  core codes, linked to the core's page) and a proof in `decisions.md` naming the
  renamed `map_index.rs` test (`narrowed_keys_are_found_by_their_lasting_id`).

`e2e/manifold/tests` was searched for every changed message and entry name: none is
asserted there (two comments mention component vars), so nothing changed and e2e
wasn't re-run.

**Commits.**

Core (`exp/agnostic-core`):

- ca40c46a `limits: what a host's backend can't carry is refused where it is written
  (P0980-P0988)`
- 800c654d `events: two `on start` handlers in one unit both run, as decided`
- fa01eb4a `ir: the narrowed handle's runtime entries get host-neutral names`
- 4311470b `sema: core messages say the host's words for a unit, not "component"`
- this log and the status page.

Manifold (`exp/agnostic-core`): 2f754b1 `The oracle re-cut: the renamed
narrowed-handle entry, and message tests in the core's new words`; then the pin on
this log's commit, and the new baseline with the README pointing at it. The core
commits are not pushed, so `Cargo.lock`'s rev lines were edited by hand.

**Verified.**

- Core `cargo test --workspace`: 452 passed, 0 failed (448 before; the four new
  tests are `generic_limits`). Toy conformance, on the interpreter, wasmi and a
  wasmtime component: 27 programs and 17 mistakes (26 and 10 before), each mistake's
  first error the same from the build and the front end.
- `hosts/bevy` `cargo test`: 10 passed, 0 failed.
- Manifold `cargo test --workspace` with the core linked: 2117 passed, 0 failed
  (after the updates above; the four that failed first were the two byte pins, the
  error index and the decision proof, each the re-cut's own change).
- The oracle: per step as in the table; the new baseline compares zero-diff.
- The game-word guard only shrank (sema 570 to 565 game words, 796 to 789 old
  names). Clippy `-D warnings` on both workspaces and `hosts/bevy`, `cargo fmt`,
  `split_tests.py --check` and `git diff --check` clean. No new file over 1,000 lines
  (the largest, `limits.rs`, is 334).

**Deferred, and why.**

- **Waits on changes and signals** need no code of their own on a data-only host: a
  `wait until` there polls (only Manifold's names say what a condition watches), and a
  dependency's waiting function is a call into another mod, refused as P0984.
- **A narrowed handle kept across a wait** (`narrowed_again`) still reaches the link
  (P0990) on a generic host that declares a narrowed handle: refusing it at the source
  needs the liveness the lowering computes, and no data-only host declares one yet.
- **Fixes.** The new codes carry help, not mechanical fixes: none of them has one
  edit that is right whatever the script meant.
- **Hearing a dependency's event** on a data-only host: the generic backend links one
  mod alone, so no dependency's events arrive; the case reaches P0984's rule only
  through a call. It wants a host that loads two mods.
- **"Component" left in Manifold-only messages** (block rules, hot reload, `sync`,
  items, cues, realms): no other host reaches them; they move with those rules.

**Design calls the next stage must know.**

- What a backend can't carry is data in the prelude (`HostPrelude::limits`), so the
  checker, the database and every tier refuse it alike; a backend that grows a feature
  drops the `Lack`. A host that links its own way (Manifold) declares none.
- A limit is refused only once the use is otherwise right: a host limit never hides a
  script's own mistake.
- A message names a unit by the host's noun (`Words::noun("holder")`), or by the
  unit's kind word when it is about one unit (`UnitSig::noun`); new core messages use
  these, never a host's literal word.
- Two `on start` handlers both run: a decision, not a gap.

### Bevy lane (2026-12-07)

A lane run beside the desktop's core work, on the laptop, branch `exp/agnostic-bevy`
from `exp/agnostic-core` at db64779f: the Bevy host's missing features, and Bevy 0.20.

**Commits.**

| Commit | Subject |
|---|---|
| 6808a448 | bevy host: Bevy 0.20.1 on Rust 1.97, pinned in hosts/bevy alone |
| 923ef6b9 | core: the generic backend reaches another carrier's units on a host that keeps instances |
| 33b4a81a | core: the generic remote test writes another carrier's pub var through its setter |
| 634058c2 | core: `+=` and the other compound assignments on a host member both read and set |
| d2e58fc8 | core: a var keeps an entity between runs on the generic backend |
| 8b8dce3f | bevy host: several scripts an entity, another entity's scripts, and Transform fields set as properties |
| 352bb8a3 | core: the generic remote entries name `patina.has.` themselves, not through a game word |

**Bevy 0.20.** `bevy = "=0.20.1"`. `hosts/bevy/rust-toolchain.toml` pins Rust 1.97.1;
the core keeps 1.96.1. The plugin built on 0.20 with no source change, so there were no
API breaks to fix.

**Core changes.** Each one is additive, and every Manifold path is untouched.

- `patina-host` `description.rs`: `guest.instances.all` (optional, `func(unit:
  string) -> list<u64>`). It lists every handle that carries a unit, and answers
  `world.all(Unit)`.
- `patina-link` `generic/remote.rs` (new), `generic/keep.rs`, `generic/link.rs`,
  `generic/load.rs`: the entries the lowering already asks for when code reaches
  another carrier's unit, now on a generic host that keeps instances:
  - `patina.has.<Unit>`: `load`, asked;
  - `patina.remote.<q>`: a nested run on the target's units, with load and save;
  - `patina.guard.remote.<q>`;
  - `patina.frames.flush` / `.reload`;
  - `patina.query.component.<Unit>` over `all`;
  - `patina.bulk.<getter>`.

  `keep.rs` gained a run record, one global holding the handle and each unit's bytes
  as loaded. Through it the caller's frames are flushed and reloaded around a nested
  call, so a call that comes back to the caller's own carrier sees and keeps its
  changes. A nested run keeps the target's paused calls as they are (`Tasks::Kept`).
- `patina-link` `state.rs`: an entity, and an optional entity, are keepable. The
  generic backend defines `patina.var.entity.found` and `.kept` (until now only
  Manifold's runtime did) as the handle itself, since a generic host's handle is its
  lasting id.
- `patina-sema` `check.rs`: `x.f op= v` on a `host set` member works when the host also
  declares a `host let` of that name: it reads the member, applies the operator and
  sets the result. P0227 still refuses a member that is only set, and now also a
  receiver that wouldn't read alike twice (anything but a local, var, setting,
  `entity`, a needed unit or a field of one), with a help to `let` it first. The doc
  is `docs/reference/errors/p02b.md`.
- `patina-sema` `prelude.rs`: `HostPrelude::member` prefers the read member of a name
  that is both read and set, wherever the prelude declares each. Before, declaring
  the `set` first made reads P0226, so no program that compiled changes.

**Design calls.**

1. **Declaring cross-entity access.** It needs no new syntax in `host.json`. The
   carrier handle (`surface.types.handles`), an attached kind and `guest.instances`
   are enough. The only new field is `guest.instances.all`, for `world.all`. The
   checker already typed `e.Unit?`, `if let`/`with` narrowing, `pub fn` calls, `pub
   var` reads, and writes through a narrowed carrier (`if let p: Entity with Health =
   e { p.Health.hp = 3 }`; `h.hp = 3` through the unit itself stays P0310, as the
   language has it).
2. **A target that has gone.** A check (`?`, `if let`, `with`) asks the host's `load`,
   so a despawned carrier or one without the script takes the `else` arm. A carrier
   that goes after the check, in the same run, gets a call on a fresh copy at its
   starting values, which is never saved: no trap. A kept handle whose entity went
   comes back as itself, and its `load` gives none.
3. **What a nested call may not do.** It runs inside the caller's run, so a callee
   that waits, starts a task or emits is refused at link, naming the function. Also
   refused: another mod's unit, `world.all(…, within:)` (a generic host knows no
   place), and `world.all` on a host with no `all`.
4. **Several scripts on one entity.** `Scripts` (an ordered list; one copy of each
   script; `new`/`with`/`add`/`remove`/`contains`/`names`) replaces `Script`. The
   backend already kept one state per (unit, handle); the plugin keys `load`/`save` by
   both, and keeps one `wake` per entity. The order within a frame:
   - entities in the order the plugin first saw them carry `Scripts`, ties in `Entity`
     order (Bevy 0.20 allocates indices downward, so `Entity` order isn't spawn
     order);
   - on each entity, every new script's `on spawn`, then every `on update`, in attach
     order;
   - then the paused calls due, entity by entity.

   `world.all` lists entities in the same order.
5. **A failed handler.** It puts back every script state it saved: its own entity's,
   and those of the scripts it called (the host journals each first save in a run).
   World changes stay made, as before.
6. **Property setters.** `bevy.pta`'s `set_translation`/`set_rotation`/`set_scale`
   functions became `host set Entity.translation/.rotation/.scale` beside the `host
   let`s. The WIT functions are unchanged.

**Tests.**

- hosts/bevy, on Bevy 0.20.1: 22 passed (compile 4, headless 8, other_entities 5,
  several_scripts 5), up from 10. Clippy `-D warnings` is clean with and without
  `window`, the windowed example builds (never run), and fmt is clean.
- Core workspace (nextest): 458 passed, 0 failed. New: `generic_remote` 8 and
  `generic_host_set` 5. Clippy `-D warnings`, `cargo fmt --check` and `split_tests.py
  --check` are clean.
- The game-word guard caught `has_component` (2 over); 352bb8a3 removes it.
- **Not run here:** the compatibility oracle (the owner runs it on the desktop). Every
  core change is in code Manifold doesn't reach, or a refusal that becomes an answer.

**Rebase note.** Desktop commit ca40c46a (not on this branch's base) adds
`patina_sema::limits` with `Lack::RemoteCalls` (P0984) to the generic backend's
limits. After the rebase, calls onto another carrier must stay allowed on a host
with `guest.instances`: drop that lack there, or make it conditional on instances.

**Deferred.**

- Hits: Bevy has no physics. A host member returning an `Entity` gives the same
  handle.
- Region queries on generic hosts.
- Waits, starts and events inside a call onto another carrier.
- Loading only the units a nested call touches (today it loads all the target's
  units).
- Readable link refusals (still P0990).

### Integration: Bevy lane onto stage 12 (2026-12-07)

The Bevy lane (`exp/agnostic-bevy`, ff4c68a6, branched at db64779f) rebased onto
stage 12 (86093a43), and its cross-carrier paths put through stage 12's limits.
`exp/agnostic-core` was fast-forwarded to the result; the remote `exp/agnostic-bevy`
is left as it was.

**The rebase.** Its commits, each rebased:

| Lane | Rebased | Subject |
|---|---|---|
| 6808a448 | 18c8349a | bevy host: Bevy 0.20.1 on Rust 1.97, pinned in hosts/bevy alone |
| 923ef6b9 | 5cc93af4 | core: the generic backend reaches another carrier's units on a host that keeps instances |
| 33b4a81a | 5ba61181 | core: the generic remote test writes another carrier's pub var through its setter |
| 634058c2 | 08603063 | core: `+=` and the other compound assignments on a host member both read and set |
| d2e58fc8 | b86c430e | core: a var keeps an entity between runs on the generic backend |
| 8b8dce3f | 1c5e2a09 | bevy host: several scripts an entity, another entity's scripts, and Transform fields set as properties |
| 352bb8a3 | ed708031 | core: the generic remote entries name `patina.has.` themselves, not through a game word |
| ff4c68a6 | bb8a38ac | proposal: the Bevy lane's stage log entry, and the status page brought up to it |

Two conflicts, each resolved in the end state's terms:

- `patina-link/src/state.rs`: stage 12 moved the generic backend's rule for what a var
  keeps into `patina_sema::limits::kept_anywhere`, so the checker and the link judge a
  var by one function. The lane's change to that rule (an entity, and an optional one,
  kept as its handle) went there, not into the link's old copy; P0985's message, its
  catalogue entry and `Lack::KeptVars`' doc name entities.
- The proposal and the status page: both entries kept, stage 12's first.

The conflict no text showed: stage 12's `Lack::RemoteCalls` (P0984) refused every call
onto another carrier on every generic host, so the lane's cross-carrier code would
never have reached its new entries.

**The limits, by what the backend needs** (f2f286e3). `RemoteCalls` is split, and two
lacks are new, each filled by `generic::limits` from what `host.json` declares:

| Lack | Refused | On a generic host | Code |
|---|---|---|---|
| `ModCalls` | a call into another mod | always (it links one mod) | P0984 |
| `OtherCarriers` | a call or `pub var` of a unit on another carrier, `other.Health?`, `with Health` | without `guest.instances` | P0984 |
| `Finding` | `world.all(Unit)`, `world.count(Unit)`, `nearby` | without `guest.instances.all` | P0989 (new) |
| `FindingNear` | finding by distance (`within:`/`of:`, `nearby`) | always (it knows no place) | P0989 |

No host is special-cased: Bevy carries cross-carrier access because its `host.json`
names `guest.instances` with `all`, and any host that does the same gets it. Where each
is refused, at the line the script wrote:

- a call onto another carrier, where stage 12 already refused it (`remote_call`, at the
  function's name), now by which lack applies;
- `other.Health?`, where the checker types it (`asked`, `asked_on`), over the whole
  expression;
- finding every carrier of a unit, where the checker reads what is found (`query_of`,
  shared by `world.all`, `world.count` and `nearby`), at the unit's name;
- `with` tests (match arms, `if let … with`, a loop's filter) and finding by distance, in
  a walk over a body with no other error (`limits::reaches`), since the checker builds
  those in several places.

The walk and the inline refusals use no new old-name identifier: the game-word guard
stayed at 565 game words and 789 old names in sema.

A var keeping an entity needs no instance function (a generic host's handle is its
lasting id), so it is allowed on every generic host with a carrier type, by
`kept_anywhere`.

The link's own refusals in `generic/remote.rs` stay as a second line (P0990), and the
module's docs say what the checker refuses first. A run-together message in
`generic/load.rs` (a missing line continuation in the snapshot refusal) is fixed.

**Verified.**

- Core `cargo test --workspace --no-fail-fast`: 470 passed, 0 failed (stage 12's 452,
  the lane's 13 (`generic_remote` 8, `generic_host_set` 5), and `generic_reach_limits`
  5: the limits by what the host declares; `world.all` refused at its unit on instances
  with no `all` and linked with one; a `?` and a call through it each refused on a host
  of singletons and linked on one of instances; a kept entity linked on singletons).
  Toy conformance (in it): 27 programs and 17 mistakes, each on the interpreter, wasmi
  and a wasmtime component, the same.
- `hosts/bevy` on Rust 1.97.1 (the pin, no `RUSTUP_TOOLCHAIN`), Bevy 0.20.1: 22 passed,
  0 failed (compile 4, headless 8, other_entities 5, several_scripts 5); the distance
  test now asserts P0989 at its line, from the checker. Clippy `-D warnings` with and
  without `window`; the windowed example built, never run.
- Clippy `-D warnings` on the core workspace, `cargo fmt` on both, `split_tests.py
  --check` and `git diff --check` clean. No new file over 1,000 lines (`limits.rs` is
  now 433).
- Manifold `cargo test --workspace --no-fail-fast` with the core linked: 2,117 passed,
  0 failed, after regenerating its error index for P0989 (the one failure before it,
  `every_error_code_is_explained_and_the_index_is_current`).
- The oracle: Manifold's CLI built on the linked core (f2f286e3; this log's commit
  changes only docs), 261 cases against `baseline-4311470b.json`: no difference.
  Manifold declares no limits and no instances, so nothing it compiles is refused or
  built differently.

**Commits.** Core (`exp/agnostic-core`): the eight rebased above; f2f286e3 `limits:
another carrier's unit needs instances, and finding every carrier their `all` (P0984,
P0989)`; this log and the status page. Manifold (`exp/agnostic-core`): d645e2c `Error index: the core's new P0989
(finding carriers the host can't find)`, then the pin on this log's commit (the
core is not pushed, so the lock files' rev lines were edited by hand).

**Deferred, and why.**

- **A call onto another carrier whose code waits, starts a task or raises an event**
  is still refused at link (P0990). The checker knows whether a function waits
  (`FnSig::waits`), but not whether its code, or what it calls, starts a task or
  emits; that wants a mod-wide pass over the typed bodies, which neither the database
  nor the toy's front end has yet.
- **Finding by a trait** (`world.all(Freezable)`) on a generic host: the generic
  backend makes no `patina.query.trait.*`, so it reaches the link. No data-only host
  offers traits on carriers yet.
- The lane's other deferrals stand (hits, loading only what a nested call touches,
  waits inside a nested call).

**Design calls the next stage must know.**

- A lack names what the backend needs, not a feature of the language: a backend fills
  it from what its host declares, so a host that declares the functions gets the
  feature, and none is special-cased.
- A refusal the checker can make where it types a construct goes there; one built in
  several places goes in `limits::reaches`, over a body with no other error.

### Stage 13: game words (2026-12-07)

The game-word guard (`crates/patina-syntax/tests/game_words.rs`) counts Manifold's
words in the core crates. This stage drove those counts down, group by group and
largest first. Each word either moved to where it belongs (Manifold's dialect, its
profile data or its backend) or, where it named a feature the core really has, took
the core's own name for that feature. Words that stay have a written reason in the
guard. The oracle was captured after each group and compared against
`baseline-4311470b.json`: no difference in 261 cases every time. The stage ran in three
passes. The second began by rebasing onto the Bevy lane's integration (core b5da59c8,
Manifold 8f910a6). The third rebased onto stage 14 (core 37b2e67a, Manifold b18fe08),
was fast-forwarded onto `exp/agnostic-core`, and moved the block words.

**Built, first pass.**

1. **Conserved types go by the core's name.** `amount` was Manifold's word for what
   the core calls a conserved type (`KindClass::Conserved`): `AmountSig` became
   `ConservedSig`, `amounts_of` became `conserved_of`, `MemberOf::Amount` became
   `MemberOf::Conserved`, and P0415's clash message takes the kind word from the
   profile. Two spellings stay, because each is a saved format: the frame-layout text
   (`suspend::type_text`, hashed into every saved frame) and the `amounts` line of the
   reload shape.
2. **What an editor offers is the host's to say.** `patina-sema/src/editor.rs`
   (Manifold's editor member tables) moved to Manifold (`dialect/editor_members.rs`).
   The language server asks the new hook `Dialect::offers(code, Offer)` whether to
   offer a member, var or setting in a unit's code; the default offers everything.
3. **The language server reads the profile, not Manifold's spellings.** Event
   completion uses the profile's `hears` prefixes. Hover and signature help use the
   new profile table `written_as` (`SurfaceProfile::written_as`, merged like every
   other table): the name a member is written under when it differs from its
   binding. In the IR, a frame's `brush` became `tool`, after `KindClass::Tool`.
4. **The core's own senses, spelled as its own.** A braced statement list is
   `statements`, not `block`; a unique value's copy requests are `copies_wanted`; the
   IR's `SPAWN` alias is gone in favour of `START_TASK`. The guard now knows the senses
   that belong to the core or a dependency (wasm's blocks in `patina-link`, the syntax
   tree's `ContextBlock`, wit_parser's `WorldItem`).
5. **Sides and audiences by the core's roles.** The checker uses the core's existing
   `SideRole::Authority`/`Local` and `ModifierClass::Rollback`/`Replicate` names:
   `local_side`, `Audience::Authority`, `local_readable`, `RollbackUse`, `rollback`,
   `authority_assets`, `authority_only`, `Words::replicate`. The JSON keys the host
   writes are unchanged.

**Built, second pass.**

6. **A found unit's handle is the core's; its members are the host's, lowered in
   place.** `world.find`'s found block was `Ty::FoundBlock` with three core nodes
   (`BlockAs`, `BlockCentre`, `BlockCell`) and Manifold's member rules in the checker.
   The core keeps the thing's lasting form (`Ty::FoundHandle`,
   `ExprKind::ThingHandle`, shown and spelled with the profile's per-handle kind word,
   `Names::found_handle`); Manifold's dialect answers its members
   (`dialect/found.rs`) through the `resolve` hook. They lower through a new seam:
   `NodeLowering::Inline`, a host node the backend lowers itself, in line, through
   `patina_ir::inline::InlineLowering` over a `Builder` (the lowerer), registered in
   `Names::inline` by `HostBackend::fill_names`. Manifold's writes the same temps the
   core did, so the IR is byte-identical. `BodyApi::take_member_mod` hands a dialect
   the `of <mod>` a member was written with.
7. **A host value read as keyed data.** `Ty::BlockState` became `Ty::Keyed(key)`: a
   value of a host type whose fields come from the data entry its key names. Which
   call gives one is the dialect's: the new hook `Dialect::call_member` may replace a
   host call's member (its result type) from the call's arguments, and Manifold's
   `world.block_at(p, as: @kind)` is typed there. P0450 and P0499, which only that rule
   raises, moved to Manifold's codes and reference; P0438 is a core code Manifold now
   borrows.
8. **A call family's handlers by the core's name.** `on request sell(…)` is the core's
   `TriggerClass::Call`; the checker's `request` fields and functions became
   `call_name`, `call_sig`, `call_place`, `call_sender`.
9. **View files by the core's name; which files are views is the host's.** The core
   had view files under Manifold's word (`ScreensIn`, `check_screens`,
   `screen_bindings`); they are `ViewsIn`, `check_views`, `view_bindings`,
   `view_subject`. The language server asked whether a file ends in `.ui.ron`; it now
   asks the backend (`DataFiles::is_view`, default none), and Manifold answers.
10. **A group audience the profile declares.** `sync(Party)` showed a var to the
    players who share a team of a kind (`Audience::Team`, the `team_kind` asset kind
    and "team" in messages, all in the core). The profile now declares group kinds
    (`"groups": { "<asset kind>": { "word", "files" } }`, `SurfaceProfile::groups`,
    `patina_host::groups`): an asset kind whose entries are keyed like the component
    that names their kind. The checker reads `Audience::Group`, finds a group kind's
    type and declaration through the table and spells its messages with the group's
    word and data directory. `Audience::part_suffix` (the engine's `team-<id>` part
    names) moved to Manifold's `decls`.
11. **A scope word the profile declares.** `on realm.happened` (an event an attached
    unit raises on the realm's carrier) read the core's `REALM` constant. The profile
    names such words (`"scopes"`, `SurfaceProfile::scopes`, joined across sources) and
    `items::scope_events` resolves any of them. Which units a realm's data lists
    (`data/scope_components/`) is Manifold's data format, so `data::realm_listed` and
    `LinkInput::realm_listed` left the core for Manifold's backend.

**Built, third pass.**

12. **A host's data files are its editor plug-in's.** The language server's hover,
    definition and completion inside a block definition (`patina-lsp/src/data.rs`)
    moved to Manifold's plug-in (`patina/src/lsp_blocks.rs`). The server asks its
    `Mods` first: `data_file_is_own`, `data_hover`, `data_definition`,
    `data_completion`, and `keyed_members` for a `Ty::Keyed` value's fields.
13. **A per-handle unit's type key goes by the profile and the host.** A dependency's
    `pub` per-handle declaration carries its type key on the surface's key line
    (`interface::HANDLE_KEY`, `handle_key`, `with_handle_keys`), found by the
    profile's per-handle kind words. The key comes from the new hook
    `Dialect::handle_key` and the unit's kind data (`KindData::handle_key`,
    `KindData::for_dependent`).
14. **A mod's block definitions and rules leave the core.** `Assets` keeps a host's
    data of a mod's assets by type (`patina_sema::asset_ext`: `AssetData`,
    `AssetExt`, `Assets::data`/`data_mut`): compared, hashed and merged with the
    rest, and never read by the core. `blocks.rs` (1,663 lines) and `BlockSig` moved to
    Manifold as `block_rules` (definitions, rules and timers, each under 1,000 lines),
    with the traits `BlockAssets` and `BlockUnit` in place of `Assets`' and
    `UnitSig`'s block methods. What a per-handle unit needs goes to the new hook
    `Dialect::handle_need` first. A part of the handle it runs for (`block.Inventory`)
    is found through its kind's global receiver (`items::handle_part`), not by
    `ThisBlock` and `block`. `check_mod` takes the dialect. The 17 codes only block
    rules raised moved with their pages (P0446, P0452–P0456, P0459–P0462, P0470,
    P0471, P0475, P0477, P0518, P0625, P0629); P0615 is borrowed.
15. **A handler keeps the host's data; timers and item data leave.** `HandlerSig::ext`
    holds a host's data on a handler, as `UnitSig::ext` does on a unit.
    `KindData::load_form` names what the host takes when a mod loads. The reload
    shape keeps those forms (`load_forms`; the saved `timer` line is unchanged), and
    its P0970 notes name the unit's kind from the prelude (`reload::check` takes
    it). `BlockTimer`, `Interval`, `ItemSig`, `MergeRule` and `UnitSig::item` moved
    to Manifold (`block_rules::timers`, `item_sig`).

The asset-data seam's doc example is a generic host's (a Bevy app's schedules);
`handle_need`, `handle_key` and `load_form` have no toy example, since the toy has
no per-handle kind. No toy-host example shows groups or scopes yet: the toy has no replicated vars and no
scopes. Both are shown by the profile tests in `patina-host`
(`a_profile_declares_its_group_kinds`, `a_profile_declares_its_scope_words`) and by
Manifold's profile.

**Counts** (game words per crate, from `game_words.allow`; old names such as
`component` are a separate rename and unchanged):

| Crate | Before | After pass 1 | After pass 2 | After pass 3 |
|---|---|---|---|---|
| patina-sema | 565 | 323 | 178 | 47 |
| patina-lsp | 83 | 62 | 46 | 3 |
| patina-db | 132 | 58 | 30 | 10 |
| patina-ir | 84 | 29 | 15 | 15 |
| patina-host | 14 | 4 | 4 | 4 |
| patina-link | 14 | 3 | 3 | 3 |
| patina-backend | 9 | 7 | 0 | 0 |
| patina-interp | 21 | 0 | 0 | 0 |
| patina-cli | 1 | 0 | 0 | 0 |
| Total | 923 | 486 | 276 | 82 |

Every count came from the guard's own regeneration (`PATINA_REGEN_GAME_WORDS=1`).
`request`, `screen`, `team`, `realm` and `loot` are gone from the core. Of `block`'s 237
entries after pass 2, 27 remain: the core's own senses (a statement block, an IR or
wasm block) and X5's and Q1's uses in `data.rs`.

**Commits.** Core (`exp/agnostic-core`, on 37b2e67a): 0dc326f8 (conserved), b79f5771
(editor offers, `written_as`), 17593013 (the core's senses), 3d538168 (sides and
audiences), cf1765cf (found handles, `NodeLowering::Inline`), c61b3cc4 (`Ty::Keyed`,
`Dialect::call_member`), 67ea592d (`call_name`), 8cc2620d (views, `DataFiles::is_view`),
5efe21c4 (group kinds), b7f4cb0a (P0450 and P0499 leave the core), 62f3ec4e (scope
words), a5ecc8c2 (this log, pass 2), a5bfa505 (data files, `Mods`), b933e35e (handle
keys), 4c5fab6f (asset data, `block_rules` leaves), 915c3b6b (handler data, timers and
item data), then this log. Manifold (`exp/agnostic-core`, on b18fe08): 20e665f to
3249971 (pass 2's eleven), 2f85fd9 (pin a5ecc8c2), a0aa687 (`lsp_blocks`), 4deaef6
(`handle_key`), 666daed (`block_rules`), 5289c07 (`item_sig`, timers), then the pin on
this log's commit. patina-bevy gets a pin of its own. Nothing is pushed, so each
`Cargo.lock`'s rev lines were edited by hand.

**Verified** (after the third pass).

- The oracle after each group (pass 1: `g1`–`g5`; pass 2: `b1-found`, `b2a-keyed`,
  `c-request`, `d-views`, `e-groups`, `f-scopes`; pass 3: `i-lsp`, `i-handle-keys`,
  `i-blocks`, `i-timers`): no difference in 261 cases against
  `baseline-4311470b.json`.
- Core `cargo test --workspace`: 477 passed, 0 failed (the new test is the asset-data
  doctest). Toy conformance passes on all three tiers.
- Manifold `cargo test --workspace` with the core linked: 2118 passed, 0 failed,
  including its reference test over the moved codes' pages and the decision proofs.
- patina-bevy, linked to this core with its `tools/link-core.sh`: see its pin commit.
- Clippy `-D warnings` on both workspaces, `cargo fmt`, `split_tests.py --check` and
  `git diff --check`: all clean. No new file is over 1,000 lines (`block_rules`'
  largest, `timers.rs`, is 880).

**Left, with a plan for each.**

- **`guest:` targets** (sema 8) and **`spawn`** (sema 5): the members the checker
  finds by target (tags, `world` and `world.players`, `draw.text`, gizmo parts) and
  spawned names (`is_spawn`). Each wants a role the profile gives a binding (a table
  of role to target, read like `written_as`), so the checker asks for the role.
- **`item`** (sema 12, ir 5, lsp 2, db 1): the held-item check (`is_item_id`) and an
  item trait's call on the run's stack (`on_item_trait`, `item_trait_call`) move to
  the dialect's `resolve` and `call_member`; `ItemStack` in messages takes the type's
  name from the prelude. The rest is a list's element, the core's own sense.
- **`block`** (sema 16): X5's queries and Q1's `Script` dispatch in `data.rs`, which
  move with their features.
- **Kept, with the reason in the guard:** `editor`, the core's side role; the
  frame-layout `amount` and the reload shape's `amounts` and `server` lines, saved
  formats; the host description's `predicted` column, a key the host writes; the IR's
  `sync` remote part, which leaves when the profile names remote parts; `block` as
  the core's statement block and IR or wasm block.

**Design calls the next stage must know.**

- A host's editor rules sit behind `Dialect::offers`; a member written under another
  name is profile data (`written_as`).
- When a word names a feature the core has, it takes the name of the core's existing
  role or class (`Authority`, `Local`, `Rollback`, `Replicate`, `Conserved`, `Tool`,
  `Call`, views). It never takes a synonym chosen only to avoid the guard. A saved or
  host-written format keeps its spelling, and the guard gives the reason.
- A host's node the core can't lower generically is `NodeLowering::Inline`, lowered by
  the backend through `patina_ir::inline`; the core keeps only the node's shape.
- What a host's words mean for an audience or a handler's event (group kinds, scope
  words) is profile data, and the core's messages take their words from it.
- A code whose only source moves to a host moves with it, page and all; one a host
  raises beside the core is in the host's `BORROWED`.
- A host's data on a mod's assets, a unit or a handler is typed data the core stores
  and hashes but never reads (`AssetData`, `KindData`); what the core must know of it
  comes through a named method (`handle_key`, `load_form`) or a dialect hook
  (`handle_need`).

### Stage 14: events, carried state and swapped code on generic hosts (2026-12-07)

Three things a data-only host couldn't do, in the order asked: wait on events and
signals, keep a unit's state across a changed script, and swap a running mod's code.
The toy host and the core are the full proof (conformance programs on all three
tiers); the Bevy host got only its API and one headless test each, since it moves
to its own repository next.

**Built.**

1. **Waits on events** (`patina-host`, `patina-sema`, `patina-link`,
   `patina-interp`, `patina-toy`).
   - A host declares the events it fires in its profile (`surface.events`: each
     event's values, named and typed; `patina_host::events::HostEventDecl`), and names
     the export that takes one (`guest.fire`: `func(event: string, payload:
     list<u8>)`, the handle second on a host of instances; checked at load,
     `generic::tasks_load::check_fire`). Its values are written with
     `patina_link::generic::Payload` (zigzag varints, 8-byte floats, a byte a bool,
     length-prefixed strings, an enum case's index), which the module decodes with
     the wire's own decoder. The checker gives each a host event (`on knock(…)`,
     `wait knock`); an unknown name is P0203 as before.
   - A paused call waits for an event of its own carrier's units (`wait opened`,
     `wait door.opened`) or one the host fires, alone, with `at_most:`, or as an arm
     of `wait first`. The pause keeps the keys of what it waits for (up to 16) and
     how far the event queue had gone; a raise or a fire delivers to every kept task
     that waits for its key, after the event's handlers, and the task is due at the
     next resume, where the wait takes the event's bytes (`generic::paused::waits`;
     the task section grows an event part, flagged in its head, so a section of
     stage 10 still reads). The interpreter tier does the same in Rust
     (`patina_interp::waits`). Signals between scripts are these raises: any unit
     on the carrier hears and wakes.
   - A wait for another carrier's unit's event (`wait foe.Health.died`) is refused
     where it is written (`Lack::CarrierEventWaits`, P0981, with help), and so is a
     call onto another carrier's unit of a function that waits
     (`Lack::CarrierCallWaits`, P0980): both reached the link as P0990 before.
   - `wait until` on a generic host polls: the backend wakes the call at the next
     resume (`wake(0)`), and the condition is read then. The reference says so.
2. **State carried across a changed script** (`patina_link::carry`,
   `patina_link::state`). The state format is eight bytes naming it, then a record
   per var: its name's key, its length, its deep type's key, its value. A new build
   reads each var from the record of its name, else its `was` names (newest first);
   a value of the same deep type is kept, an `int` into a `float` and a `T` into a
   `T?` are widened, and any other type starts the var again. Types compare deeply
   (`carry::deep`: a struct by its fields, an enum by its cases), so a struct given
   a field starts again rather than misreading. A module of singletons keeps each
   unit's bytes under its name's key too, so a unit added or removed doesn't shift
   the others. `carry::carry` and `carry::paused_dropped` give the notes a host
   shows (`Carried`: widened, renamed, reset, added, dropped, a unit dropped, a
   function whose paused calls drop), from the two builds alone;
   `GenericLinked::carried_from(&old)` is the host's call.
3. **Swapping a running mod's code.** No new export: a host saves the state from
   the old instance, instantiates the new build and loads the state, and the new
   build's decoders carry it; paused calls go on in the new code from their wait
   when every frame's function, site and layout exist in the new build (M4), else
   they are dropped. The toy's runner swaps in a program's next version (`swap N`
   in a plan, versions cut at `// next version`) on all three tiers: the built
   tiers save, instantiate and load; the interpreter carries vars by the same rule
   (copying text into the new memory) and the tasks the new build knows
   (`World::take_tasks`). The transcript shows each note as `~ …`. The Bevy plugin's
   `PatinaControl` resource fires `signal` at an entity's scripts
   (`fire(entity, "signal", payload)`), swaps in new code at the next frame
   (`swap(compiled)`; instance state is the host's already, so nothing is saved or
   loaded) and gives the notes (`take_notes`).

**New tests.** Conformance `wait_event` (own-carrier waits, `at_most`, a race),
`wait_fired` (a fired event's handler and wait, as a struct, as a `wait first` arm),
`swap_vars` (kept, widened int and optional, renamed with `was`, reset, added,
dropped) and `swap_paused` (a call goes on in new code; one whose function changed
around its wait drops); the mistake `event_wait_unknown` replaces `event_wait`, which
builds now. `patina-link`: an event wait across saves, both refusals. Bevy:
`tests/control.rs`, an event wait and a swap.

**Commits.**

Core (`exp/agnostic-core`):

- 8c76681c `host, sema: a host declares the events it fires (surface.events), and a
  wait names them`
- c0d63013 `link: generic paused calls wait for events, and a generic host fires its
  own`
- eb1e652b `interp, toy: event waits on every tier, fired events, conformance and docs`
- 00f06f10 `sema: a call onto another carrier of a function that waits is refused at
  the call`
- d95abb21 `link: saved state carries each var by name into another build of its unit`
- 70ec4f1d `toy: swapping a running mod's code, on every tier`
- ac543439 `bevy: PatinaControl fires `signal` at an entity's scripts and swaps their
  code`
- a4ae6259 `stage 14: the game-word guard holds; the toy README on carried instance
  state`
- this log and the status page.

Manifold (`exp/agnostic-core`): the pin on this log's commit, with
`ir-tests/tests/review_sites.rs`'s `Task` literal given its new `events` field. The
core commits are not pushed, so the lock files' rev lines were edited by hand.

**Verified.**

- Core `cargo test --workspace`: 473 passed, 0 failed. Toy conformance on the
  interpreter, wasmi and a wasmtime component: 31 programs and 17 mistakes (27 and 17
  before), the three tiers identical.
- `hosts/bevy` `cargo test`: 24 passed, 0 failed (22 before; `tests/control.rs`).
- Manifold `cargo test --workspace` with the core linked: 2,117 passed, 0 failed.
- The oracle, with the CLI built on the core linked: no difference in 261 cases
  against `baseline-4311470b.json`. Manifold's backend keeps its own state format,
  so the generic format's change doesn't reach it.
- The game-word guard held (the new code names none of Manifold's words). Clippy
  `-D warnings` on the core workspace and `hosts/bevy`, `cargo fmt`,
  `split_tests.py --check` and `git diff --check` clean. No new file over 1,000 lines
  (the largest, `state.rs`, is 400).

**Deferred, and why.**

- **Bevy file watch.** `PatinaControl::swap` takes new code; watching `scripts/`
  wants a watcher dependency or a poll per frame, more than a few lines, and the
  Bevy host moves to its own repository next.
- **A struct carried field by field, an enum by its case names.** The rule carries
  a value whole (same deep type) or widens it; Manifold's engine converts records
  field by field. It needs a decoder that walks the old type's fields, which the
  format already allows (the old type is only a key, so the old type's text would
  have to travel too).
- **Waits on another carrier's event.** A list of who waits where, kept by the host;
  refused as P0981 until then.
- **`start` or `emit` in a call onto another carrier** still reach the link (P0990):
  the checker knows whether a function waits (`FnSig::waits`), not whether it starts
  a task or raises, transitively.
- **P0986's wording** ("saves no older copy") predates carried state: the backend now
  keeps state across builds, but still runs no `upgrade`.
- **State saved before this stage** reads as none: every var starts again once.

**Design calls the next stage must know.**

- An event a host fires is data (`surface.events`), its values a fixed wire
  (`Payload`); a host fires through one export, by name.
- A wait for an event is woken by the run that hears it and resumed at the next
  resume, never inside the raise: the order of handlers then waits is fixed.
- Saved vars travel by name and deep type; the rule (`carry`) is shared by the
  generated decoders, the interpreter tier and the host's notes, so they can't
  disagree.
- A swap is save, new instance, load: no host needs a reload export.

### Bevy host moved to Manifold-Game/patina-bevy (2026-12-07)

The owner's call: the Bevy host leaves the core for its own repository, the cleanest
separation. Full Bevy support is a community venture; our host is a starter that proves
hosting Patina is easy.

**Done.**

- `git subtree split --prefix=hosts/bevy` carried its history: the six commits that
  touched it, rewritten to the folder's root, then one commit that makes it stand alone.
  [Manifold-Game/patina-bevy](https://github.com/Manifold-Game/patina-bevy), branches
  `exp/agnostic-core` and `main` (the same commit, 7a700521), pushed.
- There it depends on the core by git, pinned to 42b33351, as patina-manifold does, with
  `tools/pin-core.sh` (moves the pin and the README's links into the core's docs, which
  point at the pinned commit) and `tools/link-core.sh` (an ignored `.cargo/config.toml`
  patch onto a local core checkout). Rust 1.97 stays pinned there. A `.gitattributes`
  keeps LF; `cargo fmt` with its own toolchain rewrapped two files. A CI file (fmt,
  clippy with and without `window`, headless tests) runs on a pull request or by hand,
  never on a push; nothing was run. Its README now leads with the starter framing and
  how a Bevy game adds it.
- In the core: `hosts/bevy` deleted, with its workspace `exclude` and `.gitignore` line.
  `docs/hosts.md`, `README.md`, `llms.txt`, `hosts/toy/README.md`, the status page and
  this proposal (an "other hosts" note under "The Bevy host") point at patina-bevy. No CI
  workflow, script, game-word guard or size guard named it. The doc comments that use
  Bevy as an example stay. Its 27 GB `target` is gone.

**Tests.**

- patina-bevy against the git-pinned core, Rust 1.97.1: `cargo test` 24 passed, 0 failed;
  clippy `-D warnings` with and without `--features window`; `cargo fmt --check`; the
  windowed example built, not run. `tools/link-core.sh` checked against this worktree,
  `tools/pin-core.sh` at the same commit left `Cargo.lock` unchanged.
- Core: `cargo test --workspace` 473 passed, 0 failed; clippy `-D warnings`;
  `cargo fmt --check`; `split_tests.py --check`; `git diff --check`.

**Left.** The core keeps the stage log's earlier `hosts/bevy` mentions as history. The
Bevy-words lane (`patina-words`, `patina-manifold-words`) still edits `hosts/bevy` and
must move its Bevy changes to patina-bevy when it rebases. The repository has no
licence yet, as the core has none.

### Interop A1: value encoding (2026-12-07)

Design sections 2 and 3 of the mod-interfaces proposal (the owner accepted its
direction, the `.d.ts` model, on 2026-12-07): the value encoding published as a
versioned spec with a Rust crate, and the signature hash and type spelling published
and moved into the core. Interface format v2 is a later stage.

**Built.**

1. **`patina-wire`** (`crates/patina-wire`, `no_std` + `alloc`, no dependencies,
   wasm32-safe) and **`patina-wire-derive`** (proc-macro, syn 2, behind the `derive`
   feature).
   - `Writer`/`Reader` for the primitives (`varint`, `int`, `float`, `bool`, `case`,
     `length`, `tag`, `text`, `raw`), `Error`, `to_bytes`/`from_bytes`, and the
     lengths and `NONE_CASE` (`u32::MAX`).
   - `Wire` (`encode`/`decode`, plus `encode_option`/`decode_option`, so a type with
     a niche writes its `T?` untagged) for `i8`–`i64`, `u8`–`u32` (all zigzag
     `int`), `f64`, `bool`, `String`, `()`, `Box`, `Vec`, `BTreeMap` (duplicate keys
     refused), `Option`, tuples to eight.
   - `#[derive(Wire)]` for structs (named, tuple, unit) and enums, in declaration
     order, a case by its position; an enum with no values gets the niche.
     `#[derive(Spell)]` spells the Patina type (variants in snake case,
     `#[wire(rename)]`; tuple fields refused, since Patina's are named).
   - `signature`: `fnv1a`, `fnv1a_from`, `FNV_OFFSET`, `FNV_PRIME`, and `Signature`
     (`new(name).param_of::<T>().returns_of::<R>().fails_of::<E>()`, `text`,
     `hash`); `spell`: the grammar's forms and `Spell` for the core types.
   - `host::Part`: the words of a host layout's `wire` (`int`, `float`, `bool`,
     `varint`, `handle`, `text`).
2. **The specs.** `docs/reference/value-encoding.md` (patina-wire 1: primitives,
   every core row with a worked example, the niche rule, `fails`, host-run handles,
   host value types, reading rules, conformance) and `docs/reference/signatures.md`
   (the hash with its constants, the text's grammar, host spellings, five pinned
   hashes). Linked from the reference index, `docs/hosts.md`, the architecture's
   crate table and `llms.txt`.
3. **The core uses it.** The wire is a code generator (it emits the wasm that encodes
   at run time), so it can't call the crate; instead every row is built from
   `wire/prim.rs`, one emitter per `Writer`/`Reader` method of the same name, and
   `room` counts the crate's lengths. `tests/wire_agrees.rs` builds `enc`, `dec` and
   `echo` exports for 19 types (every core row, nested optionals, lists, maps, a
   struct holding rows, enums with and without values, and three host layouts),
   runs them on wasmi against the crate on 300 random values each, both ways, and
   checks each write fits the room reserved. `generic::Payload` writes with
   `patina_wire::Writer`; `patina_host::fnv1a`, `FNV_OFFSET` and `zigzag` are the
   crate's.
4. **Host value types are host data.** A flat layout declares `"wire": [...]` in its
   profile (`FlatDecl::wire`, checked part by part against its slots, carried on
   `FlatLayout`); the wire writes it part by part (`wire/host.rs`), a run of floats
   with one advance, as the point's code was. The three arms naming Manifold's
   `point`, `blockpos` and `stack` are gone from the core; Manifold's
   `prelude/surface.json` declares `["float","float","float"]`, `["int","int","int"]`
   and `["handle","text","int"]`.
5. **Signature spelling in the core.** `patina_link::wire::spell::spell(ty, prelude,
   host)` spells a type on `patina_wire::spell`'s grammar, asking the host first at
   every depth. Manifold's `offers::spell` is that call with its hook (a thing and a
   trait value by their trait's key), and `xcalls::signature` and the trait shape's
   `signature_text` build `Signature`s; Manifold keeps its own `amount <key>` rule
   at the top level, where it was.

**Commits.**

Core (`exp/agnostic-wire`, off `exp/agnostic-core` 37b2e67a):

- 765f1c0c `wire: patina-wire, Patina's value encoding for Rust, with #[derive(Wire, Spell)]`
- 3c018a7a `link: the wire is built from patina-wire's primitives, host value types are
  profile data, and signatures are spelled in the core`
- f392c01d `docs: value-encoding.md (patina-wire 1) and signatures.md`
- this log.

Manifold (`exp/agnostic-wire`, off `exp/agnostic-core` b18fe08): `surface.json`'s
three `wire` lists, `offers::spell` and `xcalls::signature` on the core's, and the
pin on this log's commit, the lock files' rev lines edited by hand (the core commits
are not pushed) with `patina-wire`'s entries added.

**Verified.**

- Core `cargo test --workspace`: 510 passed, 0 failed (473 before; 37 new: the
  crate's 17 goldens, 7 derive tests, 2 signature tests and 6 doctests, 4 agreement
  tests, 1 profile test). Toy conformance on the interpreter, wasmi and a wasmtime
  component passed; the reference's examples build.
- Manifold `cargo test --workspace` with the core linked: 2117 passed, 0 failed;
  clippy `-D warnings` and `cargo fmt --check` on `patina-manifold` clean.
- The oracle, with the CLI built on the core linked: "no difference in 261 cases"
  against `baseline-4311470b.json` (and the same before any change).
- Clippy `-D warnings` on the core workspace, `cargo fmt`, `split_tests.py --check`,
  `git diff --check`, and `cargo build -p patina-wire --target
  wasm32-unknown-unknown` (with and without `derive`). The game-word guard holds; no
  new file over 1,000 lines (`wire/mod.rs` went from 759 to 664).

**Deferred, and why.**

- **`crosses` reads `wire`.** Which host types may cross a call is still the
  checker's rule (`HostPrelude::crosses`: a vector layout, a placed thing, a carrier,
  the handle named `ItemId`). The end state is "a flat layout crosses when it
  declares `wire`" (and the `ItemId` name goes to the profile); it is a checker
  change in `prelude.rs`, which the game-word lane is editing, so it waits for it.
- **Carriers, narrowed carriers, things and trait values** stay the core's rows by
  role (two and five varints, the engine's thing enum, name and bytes). They are
  documented as host-run; a profile `wire` for a handle role, and the thing's form
  as Manifold's data, belong with the call ABI (`docs/call-abi.md`, stage A).
- **No version field on the wire.** Version 1 is what every compiler writes; the
  spec says a later version must say how a reader tells them apart (the signature
  text is the natural place).
- **The engine SDK's typed `pub_fn`** (stage B) uses `patina-wire` and `Signature`;
  `call-provider`'s postcard `u64` (a plain varint) is not Patina's `int` and must
  move to it.

**Design calls the next stage must know.**

- The bytes are positional with no tags; `T?` is untagged only for a plain enum
  (none = `ff ff ff ff 0f`) and a host's niche (placed, handle: `00`).
- Every Rust integer is a zigzag `int`, unsigned ones too, unlike postcard.
- `Spell` is separate from `Wire` (tuples have bytes but no Patina spelling); a typed
  `pub_fn` needs both on each parameter.
- A host's value types are encoded from its profile; a Rust code generator reads the
  same `wire` lists through `patina_wire::host::Part`.

### Stage 15: interface format v2 and the last movable words (2026-12-07)

The stage merged interop A1, gave interfaces their second format (design 1 of the
mod-interfaces proposal), and moved the game words that had a plan in stage 13's log.

**Part 1: interop A1 merged.** `exp/agnostic-wire` was rebased onto c0a04fb6 and
`exp/agnostic-core` fast-forwarded to it (core and Manifold alike). The deferred
`crosses` rule landed with it: `HostPrelude::crosses` reads a flat layout's `wire` and
a handle type's `crossing`, so `ItemId` crosses because Manifold's profile says so.
Oracle: no difference in 261 cases.

**Part 2: interface format v2.**

1. **Marks are syntax.** `@word` and `@word(args)` before an item or a member
   (`MarkWord` token, `Mark` node, `ast::marks`, the grammar's `prefixes`). The core's
   marks are `@computes_only`, `@waits`, `@key(ns:name)`, and `@reads(…)`/`@changes(…)`
   on a released interface's functions; a host adds its own in its profile's `marks`
   (Manifold's `@predicted`, `@predicted_on_its_first`), each a lowercase name. A mark
   written in a mod's own script is refused (P0234): the checker works out what it says.
   An `extend`'s functions take marks too.
2. **The header** is `patina-interface 2 producer=<tool>/<version> edition=<e>
   ns=<namespace>` (`interface::header`: `Header`, `Producer`; `patina_syntax::EDITION`
   is `2026`). Every key is required once; a bad header or an unknown edition is P0239.
   Diagnostics about a dependency's interface name its producer; grading treats every
   producer alike (it reads marks normalized, and ignores `@reads`/`@changes`,
   `marks::without`). Version 1 is still read: `marks::upgrade_v1` rewrites its
   comment marks and key lines as version 2's.
3. **The `// bridge(stage 4)` stubs are gone**; `interface.rs` became a module
   (`mod`, `header`, `marks`, `uses`, `foreign`), each under 1,000 lines.
4. **A dependency with no interface** (a component with no `patina:interface`
   section, or an unreadable `interface.pta`) is P0233 at each use that needs it
   (`use`, a qualified name); `if mod` still asks only whether it is loaded.
5. **Another toolchain's interface** (any producer but `patina`) may not declare
   conserved or unique values (P0235), functions that wait (P0236), offered traits
   (P0237) or code (P0239); an unknown mark is P0238 from any producer.
   `patina_db::check_interface` reads a file as a dependent would.
6. **`patina interface check <file> [--mod <id>]`** on the toy CLI, and on Manifold's
   with `--engine`, for another toolchain's tests.
7. **Docs.** `docs/reference/interfaces.md` (header, declarations, marks, notes, what
   another toolchain may write, P0233, the command, a hand-written non-Patina example
   that a test reads clean, the grammar); pages for P0233 to P0239; `grammar.md`'s
   `prefixes` and `mark` rules; `modules.md`, the reference index and `llms.txt` link
   it. Manifold's `mods.md`, `limits.md` and `host-api.md` write v2 marks.

**Part 3: the last movable words.**

- **Binding roles.** `MemberLowering` gains `steady`, `makes_carrier`, `label` and
  `part`. The checker asks `HostPrelude::lowering_of(m)` and `carrier_makers()`
  instead of matching `guest:world`, `guest:world.players`, `guest:spawn`,
  `guest:draw.text` and `guest:part`; Manifold's `surface.json` sets them. The tag
  targets (`TAGS_ADD`/`TAGS_REMOVE`) moved to Manifold's predict walk.
- **Handle lasting.** `TypeSurface::lasting` (`Lasting::{Machine, Session, Saved}`)
  says how long a handle type's value lasts; the checker's held-item and machine-local
  rules (P0407) read it, not the names `ItemId` and `WorldSpace`; their messages are
  unchanged.
- **The run's own handle.** `block` in a block's code and `item` in an item's are the
  global the unit's kind declares as its receiver (`Receiver::Global`,
  `own_global`); `on_item_trait` and `item_trait_call` became
  `on_own_handle_trait` and `own_handle_trait_call` (IR: `own_handle_trait_entry`,
  whose emitted name `patina.item_trait.*` is unchanged). The place rule's
  `n.text == "block"` is any host member that isn't a vector's own (`PLACE_MEMBERS`).
- **Renames to the core's senses:** `body_seen`, `made_carriers`, `handle_key`
  (glue), `per_handle`, `want_element`, `data_keys_lines`; the key-collision message
  takes the attached kind's word.
- **`editor` is core vocabulary**, off the word list with its reason in the guard,
  not renamed: the core's side role (`SideRole::Editor`).
- **Kept, with their reasons:** the saved formats (`amount`, `sync`, `server`,
  `predicted`, the frame layout's and reload shape's `component`), the count word
  `items` in split messages, the LSP's `items`, and `block` in its code sense in ir,
  link and lsp. The ~1,250 `old:component` names are left for the rename sweep.

| Crate | After stage 13 | After stage 15 |
|---|---|---|
| patina-sema | 47 | 1 |
| patina-ir | 15 | 11 |
| patina-db | 10 | 5 |
| patina-host | 4 | 1 |
| patina-link | 3 | 3 |
| patina-lsp | 3 | 3 |
| Total | 82 | 24 |

`old:component` went from 1,247 to 1,233 (sema 780 to 768, db 164 to 162) by the
renames above.

**The oracle.** After part 1 it found no difference in 261 cases. At the end of the
stage, with the CLI rebuilt on the linked core, part 2 changes what a build reads of a
dependency, so against
`baseline-4311470b.json` 152 of 261 cases differ, every one in a component's bytes
alone (same size; diagnostics, notes and every other file identical). Each was
classified by saving every case's components from the stage's binary and from the
binary before it (`s15-old`, which compares zero-diff with the stage 12 baseline) and
comparing them byte by byte: the only bytes that differ are the sha256 the core
module's source table keeps of `deps/<id>.pta`, the text of a dependency's interface
as the build reads it. They differ for exactly the dependencies whose interface has
marks (base-logic, base-player, base-quests, base-teams and the test mods beltworks
and rails), whose text is now read with `@` marks; those without (base-items,
base-vitals, helpers, minecarts, power-grid) hash the same. With those hashes masked,
all 152 components are byte-identical: the code built is unchanged. No oracle case's
build writes an interface section (only a shipped or published build does), so the
section's own change is proved by the tests that pin it (`publish_driver`,
`crossmod`, `published_effects`). The new baseline is Manifold's
`tools/oracle/baseline-ad91db50.json`; both older baselines are kept.

**Commits.** Core (`exp/agnostic-core`): 2902c570 (marks as syntax), 9a0d7516 (member
roles and lasting in the profile), 293f5df2 (a clippy fix in `patina-wire`'s golden test),
ad91db50 (interface format v2 and the last movable words), then this log. The
duplicated block of this log (stages 5c part 2 to 13, repeated after stage 13 by
c0a04fb6) was removed, keeping stage 13's third-pass text with its design calls.
Manifold (`exp/agnostic-core`): cfc662e (the profile's roles and lasting), bca3dfe
(interface v2, `interface check`, P0233), the new baseline, then the pin on this log's
commit. patina-bevy: the pin on this log's commit. Nothing is pushed, so each
`Cargo.lock`'s rev lines were edited by hand.

**Verified.**

- Core `cargo test --workspace`: 537 passed, 0 failed (515 after part 1; the
  22 are the marks syntax tests, the interface tests, the CLI's `interface check` and
  the lowering-role test). Toy conformance passes on all three tiers.
- Manifold `cargo test --workspace` with the core linked: 2,118 passed, 0 failed,
  including its reference test over the new codes' index rows.
- patina-bevy with the core linked: `cargo test` on Rust 1.97, 24 passed, 0 failed;
  clippy `-D warnings` with and without `window` clean.
- Clippy `-D warnings` on the core and Manifold workspaces, `cargo fmt`,
  `split_tests.py --check`, `git diff --check`, and `patina-wire`'s wasm32 build with
  and without `derive`: all clean. No new file is over 1,000 lines (`interface/mod.rs`
  is 604).

**Deferred, and why.**

- **The ~1,250 `old:component` names** wait for the rename sweep that follows.
- **The count word `items`** in split messages (sema, ir, db) goes when the profile
  names a unique handle's units; the runtime message is in built code, so it changes
  with an oracle re-cut.
- **`sync`** leaves when the profile names remote parts; the saved formats keep their
  spelling.
- **P0233 to P0239 have no toy example but P0234**: the toy builds one mod at a time
  from scripts, so a dependency's interface comes only from the toy's tests
  (`tests/interfaces.rs`), which raise each.
- **A Rust toolchain writing v2** (`cargo mod`) is the SDK's stage; the format, its
  checks and `interface check` are ready for it.

**Design calls the next stage must know.**

- A mark is syntax before a declaration, and an interface is the only place one is
  written; the checker works out each from the code.
- A reader reads v1 by rewriting it as v2 (`marks::upgrade_v1`), so there is one
  reader; a compiler hashes the text as read.
- A member the checker treats specially carries a role in the profile's lowering,
  never a target name; a handle type's lifetime is profile data (`lasting`).
- Producers are named in diagnostics but graded alike; what only Patina can promise
  (conserved values, waits, traits, code) is refused from any other producer.


### Stage 16: the old names (2026-12-07)

The rename sweep: every core name that called the core's script unit by Manifold's old
name, `component`, says `unit` (or what was meant), and, by the owner's decision of
2026-12-07 that backward compatibility no longer keeps a word, the saved and built
formats say the core's words too, and the readers kept only for older formats are gone.

**The vocabulary.** Decided once, before the sweep:

| Was | Is | Why |
|---|---|---|
| `component`, `components` (the core's script unit, in every identifier) | `unit`, `units` | the core's noun since stage 2 (`UnitSig`) |
| `Ty::Component`, `MemberOf::Component` | `Ty::Needed`, `MemberOf::Needed` | a unit a script needs on its carrier, by type |
| `QueryOf::Component`, `Held::Component`, lsp `What`/`Found::Component` | `…::Unit` | |
| `component_named` | `attached_named` | `unit_named` is the dialect's hook |
| ir `has_component` | `has_unit_entry` | `Ty::has_unit` is a measurement unit's |
| `ComponentOn`, `AddComponent`, `EntityComponent`, `WorldComponent` | `UnitOn`, `AddUnit`, `EntityUnit`, `WorldUnit` | |
| frame layout `amount X`, `component X` | `conserved X`, `unit X` | the core's class names |
| reload shape `amounts`, `component`, `timer`, part sent to `server` | `conserved`, `unit`, `load_form`, `authority` (format 3) | the core's words for each |
| host.json member `predicted`, table `assets_predicted` | `rollback`, `assets_rollback` | the modifier's class (`rollback`) |
| host.json feature `reload_adds_components` | `reload_adds_units` | |
| built names `patina.query.component.`, `patina.item_trait.`, `patina.task.spawn`, `patina.client.owners.`/`remote.`, remote part `sync` | `patina.query.unit.`, `patina.own_handle_trait.`, `patina.task.start`, `patina.local.owners.`/`remote.`, `replicated` | the core's names for each |
| split count word `items` | the layout's `counts` word (`Ty::count_word`; `pieces` when absent; Manifold's `Stack` says `items`) | the host names what its unique values count |
| `block_here`, the wire's `block` | `statements_here`, `on_cell` | |

A wasm **component** keeps the word: `Linked::component`, `ReloadShape::{from,into}_component`,
the link's componentized bytes, the toy's `built.linked.component`. The guard lists
them as the core's sense of `component` in backend, link, db and toy.

**The guard.** `old:component` went from 1,233 to 0 (sema 768, lsp 169, ir 85, db 162,
interp 35, link 5, toy 5, backend 4), and the game words from 24 to 3:

| Crate | Before | After | What stays |
|---|---|---|---|
| patina-ir | 11 | 1 | the printer's `block` instruction (a wasm block) |
| patina-db | 5 | 0 | |
| patina-link | 3 | 0 | |
| patina-lsp | 3 | 2 | the language server's `items` field (the LSP's own word) |
| patina-sema | 1 | 0 | |
| patina-host | 1 | 0 | |
| Total | 24 | 3 | |

The guard's test learns the difference between the two senses of `component`: a name
that means the wasm component is the core's sense in wasm, backend, link, db and toy
(`what_counts_as_a_word` proves it both ways), and the same word anywhere else is
`old:component`.

**What the owner's decision removed.** Each reader kept only for an older format:

- the shape ledger's kindless rows (`KindlessRow`, `PartKinds::kindless`,
  `ShapeLedger::version_with`, `record_with`, `adopt_kinds`, the db's `adopted_kinds`,
  and Manifold's `package::kindless` and its `declared_otherwise_before`): a row is
  `part version shape kinds`, and a row of three columns is refused at its line;
- reload-shape formats 1 and 2 (format 3 only);
- host.json's `kinds` alias for `types`, its `predicted` and `assets_predicted`, and
  the feature `reload_adds_components`.

**Kept, and why.**

- **The interface v1 reader** (`marks::upgrade_v1`, the header's v1 branch). The base
  library's built components (`base-combined-r2`) carry `patina-interface 1` sections
  and their released `.patina/interface.pta` comment marks, and Manifold's tests build
  against them. The base checkout is not this stage's to rebuild; the reader goes when
  base is rebuilt with v2.
- **The shape ledger's fallback** (`from_ledger`, the reload shape read from a
  release's ledger rows when a component has no section): a real path, not an old
  format.
- **Manifold's saved-value upgrade** (`upgrade::niche_carries`, R9-4): what a release
  saved is still read by the next release; that is the language's promise, not a
  compatibility path for an old compiler.
- **Messages that say a Manifold word** (`sync`, "stays on the server", about thirty in
  the db's reload diagnostics, sema's item and check messages and the language
  server's hovers): they want the profile's nouns filling them, a change of what each
  message says rather than a rename; the guard does not count prose.

**The engine** (`E:/manifold-worktrees/engine-names`, branch `exp/agnostic-names`, on
`exp/agnostic-interop` fb9adadac0): `contract-describe` writes `host.json`'s types under
`types` and its WIT closure under `wit_types`, a member's `rollback`, the
`assets_rollback` table and `reload_adds_units`, and the engine's tests that read them
read the new keys (185480f77f). The interface text and marks `cargo mod` writes are
unchanged (v2 is the core's), so its writer needed nothing; the two Patina contract
fixtures (`patina-depot`, `patina-call-user`) were rebuilt with this stage's CLI, as
their reload-shape section changed (in the fixture commit).

**The oracle.** With the CLI rebuilt on the linked core, against the new engine,
196 of 261 cases differ from `baseline-ad91db50.json`, each a `*.component.wasm`
alone (diagnostics, notes and every other file identical), and six cases' inputs
differ: the test mods whose ledgers gained their kinds column (coin, counter, door,
frost, grapple, koth). Every differing component was classified against the one the
binary before the stage's format renames writes (Manifold 4d5e2f3 on core 8f269b3e,
whose record differs from the stage 15 baseline in those six inputs only), both printed
as text (`wasm-tools print`) with the new names and the reload shape's words mapped
back: all 196 are identical, so the code built is unchanged. 163 differ in the reload
shape's words alone, 19 also in `patina.task.start`, 8 in `patina.query.unit.`, and 6
in both. The engine's WIT is byte-identical to the stage 15 baseline engine's. The new
baseline is Manifold's `tools/oracle/baseline-7f714520.json`, captured once more on the
final state (the engine with its rebuilt fixtures); the older ones are kept.
Byte pins moved with the reload shape's words: Manifold's `creatures_unchanged` (the
nova unchanged; the belt 4 bytes smaller, the towers 17), `freeze_backend`, `grapple`
and `rung10_bytes`, each with the sizes before.

**Commits.** Core (`exp/agnostic-core`): 44fe6282 (the identifier sweep), 8f269b3e
(comments), 69e91bb3 (every ledger row has its kinds), a81f38b9 (the formats and names
it writes), 7f714520 (rustfmt), then this log. Manifold (`exp/agnostic-core`): 4d5e2f3
(calls into the core take its unit names), ee06470 (the core's words in what it builds
and reads), f70a1c0 (every ledger row has its kinds), then the byte pins with the pin
on this log's commit, and the new baseline. Engine (`exp/agnostic-names`): 185480f77f
(host.json's words) and the rebuilt fixtures. patina-bevy: the pin on this log's
commit; it needed no source change (its `host.json` already says `types`). Nothing is
pushed, so each `Cargo.lock`'s rev lines were edited by hand.

**Verified.**

- Core `cargo test --workspace`: 537 passed, 0 failed (the kindless ledger test went,
  a test of a part with no fields came). Toy conformance passes on all three tiers.
- Manifold `cargo test --workspace` with the core linked: 2,113 passed, 0 failed (five
  tests of kindless rows removed).
- The engine: `affected-tests` on the branch before its rebase onto fb9adadac0,
  11,018 passed, 0 failed, 75 skipped; after it, `contract-describe --check` clean; the server's `mod_calls` tests, 17 passed and 1 ignored, among them
  `mod_calls_patina_e2e.rs`'s two (a Patina mod calling Rust functions through their
  interface, and a Rust mod calling Patina's through generated bindings), run with the
  real toolchain's `cargo` first on `PATH` (cargo-hold's shim hangs a nested build).
- `e2e/manifold` against the engine branch: 168 binaries, 531 passed, 16 failed, 42
  ignored in the one full run; each failure classified and its target rerun alone:
  - `counter` (1): the test reads the reload shape's text and still looked for
    `component counter`; it says `unit counter` now (this stage's rename). Passed.
  - `brushes` (8) and `proofs_r7_d_editor` (4): setup. The test builds the engine's
    `cargo-mod` with `--locked`, from the suite's folder, so Manifold's
    `.cargo/config.toml` (the core linked) patched the engine's build too, and the
    engine depends on the core since interop stage C (`patina-wire`, `patina-sema`).
    Run from a folder outside the checkout, the engine builds on its own lock: 9 of
    9 and 4 of 4 passed.
  - `coin` (1): `a_dropped_permission_applies_live` saw the staged save still staged
    after its step, a file-watch timing; it passed alone.
  - `magpie` (2): the known flakes (the rig's `until` at 1,200 ticks, no script
    problem); run alone, two of the same set failed again (`stopped_at_its_wait` and
  `a_scripted_brain_replays_the_same`), as in the e2e run before.
  So 545 pass and the two `magpie` flakes stay, against 544 and three before. To
  build, the suite needed four lines of test code moved to the core's names since
  stage 13 (`Db::view`, was `screen`; `Analysis::units`; `Member::rollback`) and the
  counter's line above.
- patina-bevy with the core linked: `cargo test` on Rust 1.97, 24 passed, 0 failed;
  clippy `-D warnings` with and without `window` clean.
- Clippy `-D warnings` on the core and Manifold workspaces, `cargo fmt`,
  `split_tests.py --check`, `git diff --check`: all clean (`e2e/manifold`'s own
  `cargo fmt --check` reports older drift in files this stage did not touch). No new file is over 1,000
  lines.

### Stage 17: documentation and the last cleanup (2026-12-07)

The last stage: the docs a reader outside Manifold needs, and the cleanup stage 16 left.

**Part 1: docs.**

1. **The error catalogue.** Before the stage, 86 of the 274 core codes had no toy example;
   now 76 do (198 have one). New examples: P0230 (its reason was stale: since stage 16 a
   dependency's internal functions are read under the toy's `actor`), P0233, P0235 to
   P0239, P0448, P0508 (on the toy's `knock` event) and P0621. The reference test learned
   three fences: a ```` ```patina-interface ```` block is the interface a dependency
   built by another toolchain ships (named by `deps=`, building nothing itself), and a
   `patina` fence may say what a host's project file would (`missing=<id>`, a dependency
   with no interface; `optional=<id>`; `contract=yes`). Stale reasons were tightened
   (P0964 and P0970 to P0975: the toy keeps its `saved` vars in its store, not in parts
   the shape ledger versions). Each code still without one says why in a line: a host
   feature the toy doesn't declare, a compiler invariant, or a prelude error no mod
   writes.
2. **`decisions.md` split.** The language's decisions moved to the core's new
   `docs/decisions.md`, host-neutral: 149 entries in 19 sections, 126 proved, 4 with no
   code, 19 `untested` (a part no core test, error or conformance program shows yet).
   Manifold's file went from 668 entries to 540 (494 proved, 39 not built, 7 no code,
   none untested): 172 moved, and 44 mixed entries kept only their Manifold part there.
   Manifold's file links the core's. The core's checker is
   `crates/patina-toy/tests/decisions.rs`: a proof names only core tests, core errors
   (raised by a test, a conformance mistake or a catalogue example), conformance
   programs or reference examples, and the test keeps `docs/decision-proofs.md` current.
   Manifold's checker reads its smaller file unchanged.
3. **Manifold's prose deduplicated.** Nine pages (its reference's statements, types,
   expressions, lexical, items, waits and tasks, events, components and data, and
   `limits.md`) link the core reference's headings instead of restating its rules and
   keep only Manifold's; with the decisions split, about 1,630 lines went and 400 came.
4. **The mod-interfaces proposal** moved into the core as
   `docs/proposals/2026-12-07-mod-interfaces.md`, marked built, with a stage log (A1;
   stage 15's interface v2; the engine's B and C; this stage's version 2 only) and its
   deferrals. `docs/hosts.md` gained "Mods that call each other across languages".
5. **The top-level docs:** the README and `llms.txt` link the interfaces, the encoding,
   signatures and `decisions.md`; the toy's README names `patina interface check`; the
   status page is rewritten as the final state, and this proposal's top has its outcome.

**Part 2: the cleanup.**

1. **Messages in the host's words.** The reload, item, check, data and language-server
   messages that said Manifold's nouns (the engine, the server, client code, players'
   machines, component, `sync`, predicted, items or coins) read the profile's: the
   `Words::noun` roles, four new ones (`authority code`, `held`, `held help`, `destroy
   help`), and `Words::modifier_word` and `local_side_word` for a modifier's or the local
   side's word. Manifold's `surface.json` names the new roles, so its messages say what
   they said, except a moved value's "coins or stacks", now "items or coins", and a few
   neutral rewordings no Manifold word reproduced ("`sync` vars" for "synced vars", "a
   context block" for "a `server { }` block", "unique values" for "stacks" in P0706 and
   P0726). A tool's setting, hovered, says "An option of the brush" again, the kind
   named by the word the profile declares it with. Pinned:
   `crates/patina-toy/tests/messages.rs` (P0201 and P0415 on the toy say `toy` and
   `actor`) and the surface unit tests. The locals holding those words are
   named `replicate` and `conserved_word`, so the game-word guard holds at 3.
2. **The interface v1 reader is gone** (`marks::upgrade_v1`, the header's version 1
   branch): a version 1 section is P0239. What was found: the driver builds every
   dependency it has the source of, and reads a component's section only for a folder
   with no scripts, so no build of the oracle reads base's version 1 components; the
   oracle builds base from source (its `base/<pack>` cases and the shared dependency
   folder). Two of Manifold's test supports read base's committed release interfaces
   (`.patina/interface.pta`, version 1 comment marks); they now build each pack's surface
   from its scripts (`review_driver_support/base_surfaces.rs`), as the driver does. Base's
   committed release files keep their comment marks until base is rebuilt; grading reads
   them as version 2 text, so their old marks read as comments.
3. **The engine's pins.** On `exp/agnostic-interop`, `patina-wire` and `patina-sema`
   move from 14c4ea9e to this stage's last core commit, and `patina-manifold` (for
   cargo-mod's tests) from 15d3fc9 to Manifold's, in the engine's `Cargo.toml` and
   `Cargo.lock` and in the standalone locks that carry `patina-wire`
   (`manifold-host-web`, `manifold-launcher-web`, `canary-web`). No manifest of a pinned
   crate changed between the pins, so each lock changes only in its rev lines. The
   test-mod fixtures stay as built at Manifold 904a57d.
4. **Manifold's tests on version 2.** Its grading tests wrote interfaces with version
   1's comment marks; they write `@waits`, `@computes_only`, `@predicted`, `@key(…)` and
   `@reads(…) @changes(…)`.

**Commits.** Core: c5cfee6e (catalogue), 47f4eac9 (decisions), d87cac17 (messages),
3eab0575 (version 2 only), 46cec5f3 (mod-interfaces proposal, hosts.md), 7d3d349b (the
guard's locals), c55170ad (a tool's option names its kind), then this log. Manifold:
1c2f46e (decisions, prose), efede01 (profile words, base surfaces), 61e10d5 (the
grading tests' version 2 marks), then the pin on this log's commit. patina-bevy: the
pin on this log's commit. The engine: the pins above. Nothing is pushed.

**Verified.**

- Core: `cargo test --workspace`, 543 passed (537 before: the decisions checker, the
  toy's message pins and the surface test are new), the reference and catalogue test
  and the toy's conformance among them; after the last change, `patina-lsp` again (17).
- Manifold: the full workspace, 2,113 passed, after four failures fixed and rerun alone:
  the two grading tests on version 1 marks, the brush hover's wording, and the in-wasm
  build test, which compiled during the `setting_doc` change.
- patina-bevy: 24 passed, 3 ignored; clippy with and without `window`.
- The oracle against `baseline-7f714520.json` (engine 9cd936e4c6): no difference in
  261 cases, so no new baseline.
- Clippy `-D warnings`, `cargo fmt`, `split_tests.py --check` and `git diff --check`
  clean in each repository. `e2e/manifold` didn't run: no format the engine reads
  changed.

**Deferred.** On [the status page](2026-12-07-agnostic-core-status.md), each with its plan.

### Stage 18: calls between mods on generic hosts (2026-12-08)

A data-only host now runs several mods that call each other. `host.json`'s
`guest.mods` names four members (`call`, `serve`, `loaded`, `things`), and the generic
backend builds the call ABI over them ([Calls on a data-only host](../hosts.md#calls-on-a-data-only-host)).

**What was built.**

- **The call ABI** (`patina-link`'s `generic/calls/`). A call names its target by two
  FNV-1a ids: the unit's (`<mod>::<Unit>`) and the function's (`<mod>::<Unit>.<fn>`, or
  `<trait's mod>::<Trait>::<fn>` through a trait). Arguments and answers cross as
  patina-wire 1 bytes. The caller's module calls three low-level functions
  (`patina.generic.call`, `patina.generic.things`, `patina_ir::MOD_LOADED`); the link
  answers them through the host's imports (`calls::glue_fns`), and an interpreter answers
  them itself, so the interpreter, wasmi and wasmtime run the same PIR. The `serve`
  export runs a called function as a run of its own: what it raised heard, persisted vars
  saved, the wake told and the state kept only when it returned (`around_kept_if`). A
  failure keeps nothing and answers `err`, which the caller handles as any `fails`, so
  it undoes that call alone.
- **What a mod says of itself.** Each linked mod's `CallTable` (`serve`, `call` and
  `offer` lines) goes in the component's custom section `patina:calls` and in
  `GenericLinked::calls`. `calls::Router::register` checks it against the manifest's
  dependencies before anything runs: a call into an undeclared mod, a required
  dependency not loaded, a function not served, and a signature mismatch are each
  refused.
- **Traits across mods and finding by trait.** `world.all(Trait)` and `thing.Trait?` ask
  `guest.mods.things` with the find id, the trait's key and shape hashed, so a mod built
  against another shape of the trait finds nothing. A call through what is found goes to
  the mod's own unit directly, and to another mod's through `call` with the method id.
- **`if mod`** asks `guest.mods.loaded`.
- **Limits.** `GenericBackend::limits` lacks `ModCalls` only without `guest.mods.call`,
  and has two new lacks: `ModsLoaded` (P0984, `if mod` of an optional dependency without
  `loaded`) and `FindingByTrait` (P0989, without `things`). A third, `ModEvents` (P0984),
  is always lacked: a handler of another mod's event. Before this stage the handler
  built and was never called; now the checker refuses it at the event. The P0990s of
  stage 17's status page are gone: `if mod` and finding by trait build where the host
  declares the members, and a mod whose things are wide (one kept across a `wait`) links,
  with a wide thing's lasting form being its handle.
- **The toy.** Its WIT gained `interface mods` and the `serve` export, its `host.json`
  `guest.mods`, and its prelude `world`. `patina-toy` runs several mods in one run on
  every tier: `mods.rs` parses a program's `// mod <id> [uses …] [unloaded]` lines,
  `run::wasm` and the wasmtime support each keep one store with an instance a mod, and
  `run::interp::mods` gives each mod its own interpreter world.
  `tests/mods.rs` also checks that each component's `patina:calls` section equals the
  link's table and the interpreter's.
- **Conformance** (`conformance/mods/`, identical on the interpreter, wasmi and
  wasmtime): `call`, `fails` (a failed call undoes only itself), `trait_call` (one's own
  unit and another mod's), `find_trait` (an unloaded mod offers nothing), `if_mod`,
  `undeclared` (refused before running), `reenter` (a call back into a running mod
  traps), and `kept_thing` (things kept across a `wait`, called after it).
- **Docs.** [Writing a host](../hosts.md) (the guest table, "Calls on a data-only host",
  what a data-only host can't do), the toy's README (section 10), the error catalogue
  (P0984 and P0989; P0820's fix no longer hears another mod's event),
  [Modules](../reference/modules.md), and the status page.

**Calls made overnight.**

1. **Re-entry is refused.** A mod already running, the caller or one further out, can't
   be called until its run returns: the host traps the call (`Router::enter`). So a call
   never touches its caller's state, and the caller's frames needn't go to the host
   around it (the foreign-call guard is "never"). Mutual recursion across mods is the
   price; a host that wants it needs frames sent around each call, as Manifold's are.
2. **Fuel and traps follow the run.** A call is a nested run on the caller's store, so
   it spends the run's fuel, and a trap in the callee ends the run that started it. The
   interpreter gives a nested call its own budget, since its budget is per machine.
   Containing a trap to one call would need a store per mod, and a failed call is
   already contained by `fails`.
3. **One `guest.mods` object** with four members, not four top-level fields: they come
   together (`call` with `serve`; `things` needs `call`), and the load checks that.
4. **The find id hashes the trait's shape**, not only its name, so two mods that disagree
   on a trait's functions never call each other through it.
5. **A singleton host reaches its own offers directly**, through a ctx global the run
   sets, never through `call`: on a singleton host the run's own copy is the unit's only
   one, and a call through the host would be refused as re-entry.
6. **Wide things are carried, not refused.** A generic handle is its lasting id, so a
   wide thing's lasting form is its handle (never a cell). The trait guard sends the
   frames for every call that may reach an own unit when things are wide, since lowering
   passes a wide thing's lasting form where a narrow one's offer stands.
7. **Waiting functions don't cross mods** (P0980, now saying "another mod"): a call into
   another mod runs inside the caller's run, with nowhere to keep it paused.
8. **Another mod's events are refused** (`Lack::ModEvents`, P0984) rather than built and
   dropped. Carrying them is deferred.
9. **The toy gained `world`**, a unit type with no functions, for `world.all(Trait)`.
10. **The call table is a custom section**, `patina:calls`, so a host can register a
    component it didn't link (one built elsewhere) from the bytes alone.
11. **`undeclare <mod> <dep>`** is a plan option, so a conformance program can show the
    router's refusal without a second manifest format.
12. **Swapping is refused with several mods** in the toy's runners. A swap of one mod among
    several needs each mod's next version, which the program format doesn't write yet.

**Deferred.**

- **Bevy.** Its host would route calls between several mods' components and serve them
  with its own world's fuel; that is a new plugin API (mods as assets with manifests),
  not a few lines. Its `host.json` declares no `guest.mods`, so its scripts are refused
  as before.
- **The toy's `patina run`** runs one mod; several mods run only in the test harness.
  *Plan:* a project folder of mods, each with its `patina.toml`.
- **Events between mods** (`Lack::ModEvents`): the host would route a raised event to
  each loaded mod with a handler for it, through a `guest.mods` member, as `fire` does
  for the host's own.
- **Hearing a called mod's events in the caller's order**, and **calls from a function
  that waits**: both need a paused call to span mods.

**Verified.**

- Core: `cargo test --workspace`, 544 passed (543 before; the toy's `mods` harness is
  new), after the one failure fixed and rerun alone: the game-word guard counted
  `CallTable::of_component` as an old name, now `from_component`, the wasm sense the
  guard allows in `patina-link`. The toy's conformance, `conformance/core` and
  `conformance/mods`, among them.
- The oracle: Manifold's CLI built on the linked core, against `baseline-7f714520.json`:
  no difference in 261 cases. The engine checkout was `exp/agnostic-interop`
  (b79e3e0fa8), whose only changes on the baseline's 9cd936e4c6 are lock rev lines and
  a spec, so the record names a different engine input and nothing else.
- Clippy `-D warnings` on the crates touched (patina-toy, patina-link, patina-interp,
  patina-host, patina-sema, all targets), `cargo fmt`, `split_tests.py --check` and
  `git diff --check` clean.
- Manifold and patina-bevy use none of what changed (no `GenericLinked` or `Guest`
  literal, no `Lack`, no interpreter `Stub`), so neither is re-pinned; Manifold's CLI
  built on the linked core for the oracle. Nothing is pushed.

### Stage 21: Manifold's last rules out of the core, and the core's decisions proved (2026-12-07, Lane B)

Two parts: the rules the status page listed as "Manifold rules still in the core", and
the 19 core decisions `decision-proofs.md` listed as `untested`.

**Part 1: the rules, as profile data any host may state.** Each of the six was a
Manifold fact written into the core. None needed a `Dialect` hook: each is a fact about
a host (a size, a type's name, what a member gives where), so each became data in the
profile, read by a core rule that names no host, and the codes stay the core's.

| Was in the core | Is | Manifold's profile says |
|---|---|---|
| `MOTION_BYTES = 64`, checked when a trait is named `Motion` (P0851) | `types.traits.<Trait>.bytes`: the most bytes a struct offering that host trait may take | `"traits": { "Motion": { "bytes": 64 } }` |
| `PLAY_CUE` (`Client.play_sound`): gives `Cue` in client code, and P0303's cue help | `lowering.members.<target>.local_gives`: the host type the call gives in a local side's code; P0303's help names the member and type | `"Client.play_sound": { "local_gives": "Cue", … }` |
| `WORLD_REACHING` (the same target): a bare call where there is no entity | `lowering.members.<target>.acts_at_place` | `… "acts_at_place": true` |
| `prelude::SCRIPT`, its `world.` prefix and the narrowed handle (`Player`) it is called with | `types.script`: `{ name, global, takes }`; `script_shaped(f, takes)`, `script_targets(prelude, …)`, `ScriptCall { name, arg }` | `"script": { "name": "Script", "global": "world", "takes": "Player" }` |
| P0407's "an item's id lasts the session", "a cue is the machine's that played it", and the `holder.Tracker.saw(item: item.id)` example | messages by the handle's `lasting`, naming its type | (its `lasting` table, unchanged) |
| the postcard writer's fault, "the engine can't carry" | "the host can't take as plain values" | |
| the shape hash's salt `sync` | `replicated` | |

Without a `types.script`, a host has no data script type and `Script` is an ordinary
name; without a `traits` entry, a host trait has no size limit. `docs/hosts.md`'s type
and lowering tables list the new keys (and `crossing` and `lasting`, which they missed);
the P0851 and P0303 catalogue pages say where the data comes from. Core proof:
`crates/patina-link/tests/generic_host_rules.rs` (P0851 and P0303 on a small generic
host), and `patina-host`'s unit tests of the new keys.

**Part 2: the decisions.** 18 of the 19 proved; one stays `untested`. Each proof is a toy conformance program or a core
test, named in the entry's `<!-- proof: … -->` (so `decision-proofs.md` shows them):

- conformance programs: `order` (operands left to right, `x op= e`), `rates` (each time
  unit, with P0902), `rounding` (halves, near-halves, 2^52 − 0.5, saturation),
  `case_defaults`, `enum_names`, `map_repeated`, `extend` (a struct and the toy's host
  type `Clock`), `top_level`, `deep_waits` (32 deep runs, the 33rd frame faults),
  `cancel_first` (a task cancelled before its first line), and `away` (an owner away
  and back: one wake, no catch-up, an event while away unseen), on a new toy plan part,
  `// run: away <from> <to>`;
- IR tests (`crates/patina-ir/tests/proofs_kept.rs`): the owner away and back, a frame
  that matches no wait (fails the run, never reruns the first line), a run's `split` of
  more than it holds (the fault names both numbers, at the line), an amount of 0, and a
  loop over handles that waits (P0819) beside one over numbers that may;
- toy tests: `mods_and_files.rs` (a `pub event` heard by another mod and a private one
  refused, at the checker; top-level `fn` and `let` read from another file) and
  `kept_state.rs` (over a toy backend whose units' vars are each one saved part: an
  upgrade that can't read an older list or map, with P0963; an old enum var read as
  `Weather as saved`; a save that can't be taken live, written with P0971 and P0972).

Left `untested`: "Every host call's answer is read". The generic backend reads no
refusal with its reason; the profile's `sited` members are honoured by Manifold's
backend alone, and building one is Lane A's area (`patina-link/src/generic`).

Manifold's own decisions (its `decision-proofs.md`): of 540, none is marked `untested`;
494 are proved, 39 are not built (all or part) and 7 have no code, so 46 have no test
that shows them built.

**Calls made overnight.** Each decided here, for the owner's review:

1. **Profile data, not dialect hooks, for all six.** Each was a fact about a host (a
   size, a type and the global it names, what a member gives on which side), so data a
   Bevy or headless host can state without code; the rules that read it name no host,
   and the codes (P0851, P0303, P0407, P0313, P0314, P0611) stay the core's. No code or
   catalogue page moved to Manifold.
2. **`Script` became a host-declared data script type** (`types.script`), not just a
   parameter of the old rule: without it a host has none, and the name is free.
   Manifold's checks of a script's name and shape (P0624) were already its own.
3. **Messages changed wording, not Manifold's output.** P0851 says "takes a `Motion` of
   at most 64"; P0303's help names the member and the type; P0407 names the type and
   its lasting; P0313/P0314 say "a Player" and "its value". Manifold's tests pinning the
   old words were updated; no oracle case raises any of them.
4. **Found, not moved** (not on the list): checker rules still name the host globals
   `world` and `data` (`check.rs`: `world.add`, the data's `all`, `random`'s seed) and
   `brains.rs` reads `world.` names. They want the same treatment: a profile role for
   each global.
5. **From Part 2** (the proofs): the interpreter didn't enforce the 32-frame limit the
   wasm tiers did, so the tiers disagreed; both now read `task_rt::MAX_FRAMES` (a bug
   fix). The host refusal stays `untested`; the plan is a refusal the generic backend
   reads (a member that `refuses`, answered with a `result`, faulting at the call's line
   with the reason), then a toy member that refuses. P0963's words for an older list or
   map ("no earlier version … saved a var `items`") mislead, since one did: it should say
   the release saved a list or map an upgrade can't read. Amounts are proved on the
   interpreter's stub, which keeps them (the generic backend still has no conserved
   kinds, P0983); the upgrade test covers lists and maps, since the toy's prelude has no
   handle type. A payload enum has no `.name`, and `==` on text is P0903, so
   `enum_names` uses plain enums.
6. **The oracle's engine.** The baseline's engine (9cd936e4c6, `exp/agnostic-names`) has
   no checkout now; the run used `engine-interop` (b79e3e0fa8), which differs from it
   only in Cargo pins and a spec page, nothing the CLI reads.

**Commits.** Core (`exp/agnostic-laneb`, from 912e209c): 6f6d4432 (the rules
as profile data), 01983d87 (the interpreter's frame limit), c4b535b9 (the toy's `away`
plan), fd625845 (the proofs), then this log. Manifold (`exp/agnostic-laneb`, from
1a6990c): 021c633 (its profile states them; tests and the e2e limit test read the new
words), then the pin on this log's commit. Nothing is pushed: `Cargo.lock`'s rev lines
were edited by hand.

**Verified.**

- Core `cargo test --workspace`: 558 passed, 0 failed (543 before), the toy's
  conformance (now with 11 more programs), the reference and the decisions checker among
  them. `decision-proofs.md`: 144 proved, 4 no code, 1 untested.
- Manifold, with the core linked, the crates changed: `patina-manifold` and
  `patina-manifold-db-tests`, 1,752 passed, 0 failed, against engine `engine-interop`
  (a first run against `hit-region`, engine `next`, failed in setup: that engine
  describes no `Entity.interacted`; it was stopped). The full workspace and
  `e2e/manifold` didn't run: no format the engine reads changed. `e2e/manifold`'s
  `engine_limits.rs` was edited (the motion limit read from the profile) and wasn't
  compiled.
- The oracle, once at the end: against `baseline-7f714520.json`, no difference in 261
  cases (the engine input differs, as above). No bytes changed, so no new baseline.
- Clippy `-D warnings --all-targets` on both workspaces, `cargo fmt`, `split_tests.py
  --check` and `git diff --check`: clean. No new file is over 1,000 lines.

**Deferred.** On [the status page](2026-12-07-agnostic-core-status.md): the refusal's
proof, and the globals `world` and `data` the checker still names.

### Stage 21, part 2: the host's globals, types and events as profile roles (2026-12-08, Lane B)

**What moved.** The core named some of Manifold's globals, types and events by name.
Each now comes from a role table in the profile. The core knows the role, and the
host's profile says which of its prelude's names plays it
(`patina-host/src/roles.rs`):

- **`globals`** (`world`, `data`): `all(T)` and `count(T)`, the `bare` functions, a
  data script's units, and the LSP's brain-slot and data-script renames read the
  `world` global. `all(Kind)` and `revision(Kind)` read the `data` global.
  `types.script` loses its `global`, since its world is the `world` role.
- **`types.roles`** (`place`, `cell`, `cell_offset`, `conserved_error`, `group`,
  `marker`, `area`): these replace `Vec3`, `BlockPos`, `BlockOffset`, `AmountError`,
  `Team`, `Marker` and `Area` in the checker, `unique.rs` and the IR's area matches
  (`Ty::is_area` is gone). The cell constructor is the `cell` type's own name.
- **`event_roles`** (`settings_changed`): P0501's "never comes" for a unit with no
  settings.
- **`types.type_calls`**: types whose functions code calls on the type itself
  (Manifold's `Loot.roll(…)`).
- **`part_waits`**: the part events code may wait for, each with the host event that
  wakes it. This replaces `PathFollower.arrived` and `Entity.path_done`.
- **Lowering `bare`**: a `world` function called by its bare name. This replaces the
  hard-coded `now` and `random_offset`.
- **Layout words to layout shapes**: the cell codecs, settings and `kept_anywhere`
  matched the repr words `point`, `blockpos` and `stack`. They now match a float
  vector, a whole vector and a unique layout written `handle, text, int`
  (`Ty::is_counted_kind`).
- **Carriers by role**: the interpreter names a global by its own name, not
  `world.<name>`. `made_carriers` finds the carrier by its handle role, not `"Entity"`.

Manifold's `surface.json` declares all of these. The toy declares only `world`, the global
stage 18 gave it for `world.all(Trait)` (added when this stage was rebased onto stage 18).
Its other globals (`console`, `store`, `clock`) play no role.

**P0963.** When an earlier release saved the var with a type an upgrade can't read (a
list, a map, an optional or a handle), the message now says so: "an earlier version of
`Keeper` saved its var `items` as `[int]`, which an upgrade can't read". The db keeps
those vars in `UpgradeSig::old_unread`. A var no release saved keeps its old words.
`kept_state.rs` pins both. Manifold's `lang_core_1.rs` pin for an optional var now
reads the new words.

**Left in the core, each with its reason:**

- `entity`: the core's own carrier noun and carriage (`Repr::Entity`, `.entity`,
  `entity.model.part`). It isn't a game word (the game-word guard agrees).
- Manifold's brains (`Brain`, `Tag`, `recall`/`remember`/`forget`, the memory kinds, a
  brain file's `params`, `senses` and `memories`, the `memory` asset kind): a whole
  subsystem, so it wants its own stage, not a role table.
- The asset kind `player_component` (`items.rs`): the asset catalog's vocabulary. It
  wants an asset-kind role table, together with `memory`.
- The reload shape's `EntityRef` and `AssetRef` (`patina-db/src/reload.rs`): the reload
  format's own words, to change with that format's next version.
- The host description's `guest.world` (the WIT world): Lane A's section.
- The protocol fields `block` (the IR printer), and `items` and `data` (LSP JSON): wire
  names, not host words.
- Manifold's dialect still writes `world.` in `brains.rs` and `scripts.rs`. That is the
  host's own code, which may name its own global.

**Calls made overnight.**

1. **One role table per class, not one entry per rule.** Each rule reads a role (the
   `world` global, the `cell` type), so a second host fills a role once and every
   rule that reads it follows. A role with no name is a rule the host's scripts never
   meet. That matches how Stage 21's profile data behaves when absent.
2. **`types.script.global` removed** (it was added in part 1). The data script's world
   is the `world` global role. Two places naming one global could disagree.
3. **Layout words became layout shapes, not a fourth role table.** A codec cares how a
   value is laid out, not what the host calls it. A float vector is read as three
   floats on any host.
4. **`now` and `random_offset` became a lowering flag (`bare`), not a role.** Any
   `world` function may be bare, and the profile already keys member facts by target.
5. **P0963 keeps one code.** A var that was saved but can't be read gets different
   words, not a new code: the fix is the same (don't read it in `upgrade`).
6. **`settings_changed` and `Loot` moved too.** Part 1 had listed them as left. Each
   fit an existing pattern in a few lines (an event role, a type list).

**Test hosts.** Four generic-backend tests had relied on the hard-coded names: two
declare `host let world`, and two name their vector `Vec3`. Their profiles now declare
`"globals": { "world": "world" }` and `"roles": { "place": "Vec3" }`. A second host
that used those names without declaring them needs the same two lines. The
`patina-bevy` profile wasn't checked here.

**Verified.**

- Core `cargo test --workspace`, once: 548 passed and 11 failed. The 11 were the four
  test hosts above. After their profiles were fixed, those four targets passed (21
  tests), giving 559. The toy's conformance, the decisions checker and the game-word
  guard passed in that run.
- Manifold, with the core linked: `patina-manifold` and `patina-manifold-db-tests`,
  1,752 passed and 0 failed, against engine `engine-interop`. The first run, before
  `type_calls` and `event_roles`, failed only on the P0963 pin for an optional var.
- The oracle, once at the end: against `baseline-7f714520.json`, no difference in 261
  cases. As in part 1, the engine input differs (`b79e3e0fa8`). No bytes changed, so
  there is no new baseline.
- Clippy `-D warnings --all-targets` (core workspace; Manifold's changed crates),
  `cargo fmt` on both, `split_tests.py --check crates` and `git diff --check`: clean.

**Integrated onto stage 18** (branch `exp/agnostic-integrated`, rebased from
`exp/agnostic-laneb` onto 38ea299a; `exp/agnostic-laneb` is left as it was).

- **Conflicts.** Each was resolved by keeping both designs. The toy's `Plan` keeps
  stage 18's `undeclared` and part 1's `away`. The stage log keeps 18, then 21, then 21
  part 2. The status page keeps stage 18's list of deferred items and stage 21's
  decisions and host names.
- **What stage 18 needed from the roles.**
  - The toy's new `world` global now plays the `world` role (`"globals"` in
    `hosts/toy/host.json`).
  - P0989's message names the host's world, not a hard-coded `world.`.
  - Part 1's proof of X4 had a pub event heard across mods. Stage 18 refuses that on
    the toy as a host limit (P0984), so the proof now reads "another mod *finds* a pub
    event, and not a private one". The pub event is refused only by P0984, and the
    private one is not there at all. `decisions.md` links the new name.
- **Verified.**
  - The toy's `conformance` and `mods` targets passed before the full run.
  - Core `cargo test --workspace` ran once: 559 passed and 1 failed (the X4 proof
    above). That test and the decisions checker then passed, giving 560.
  - Clippy `-D warnings`, fmt, `split_tests.py --check crates` and `git diff --check`:
    clean.
  - Manifold and Bevy are pinned to this branch's head, as their own commits say.

### Stage 19: the data-only host's lacks lifted by what it declares (2026-12-08)

Five things a data-only host couldn't do. Each is now carried when `host.json`'s `guest`
section declares the members it needs, and refused with its old code when it doesn't. Four
are built. Conserved amounts and kept unique values (item 2) are left with a plan, below:
they are a host ledger with its own undo, larger than the other four together.

**What was built.**

- **Random numbers** (P0982). `guest.random` names the host's seeded draw,
  `draw(site, subject, low, high) -> s64`, and `random(…)` lowers to it. The toy declares
  a seeded SplitMix draw. Without the member the checker still refuses `random`.
- **Finding carriers** (P0989). `guest.find.all` lists every carrier of a unit, and
  `guest.find.near` lists those within a distance of a place, nearest first. `all` moved
  out of `guest.instances`, which now only loads and saves. A host of singletons that
  declares `find` reaches carriers too. The toy has one `Spot` at the origin, and after
  Lane B's roles its `Vec3` plays the `place` role that `within:` and `of:` read.
  Finding what offers a trait by distance stays refused (new `Lack::TraitsNear`, P0989).
- **Structs and enums across a swap.** Saved state is now `patina-state 3`.
  - A struct, or an optional one, is written as records of its fields: name key,
    length, saved type key, value.
  - An enum is written as the key of its case's name, then that case's values as
    records.
  - A struct or enum is saved as its kind and name (`struct Post`), so another build
    reads it by its parts' names. Each field is kept, widened or started again as a var
    is. An enum keeps its case by name, wherever it stands, and a case the enum lost
    starts again, with a new `Carried::CaseDropped` note. Notes name a field by its path
    (`Den.at.x`).
  - Lists and maps keep the shared cell codecs, compared whole, so Manifold's codecs are
    unchanged.
  - The interpreter's swap follows the same rule.
- **Releases and upgrades** (P0986, P0964, P0970 to P0974).
  - A unit's persisted vars are one saved part, `generic::releases::saved_part`, which
    the shape ledger versions. The reload checks compare its kinds in the core's words
    (`I64`, `F64`).
  - After each run the store keeps the part's version beside the vars, under
    `<unit>--version`.
  - On a module's first run, a store version older than the build's runs the unit's
    `upgrade(old)`. Its old fields come from the store (`patina.upgrade.old.*`).
  - `Front::with_upgrade_reads` gives the interpreter the same old fields, and the front
    end now lowers upgrade bodies.
  - The toy's conformance plans gain `release N`: keep the store, start the next version
    from it, and run its starts (`Tier::release`, `Next::Release`). The reference fences
    gain `after=` and `released=`, so P0964, P0970, P0972 and P0974 have toy examples.
- **Conformance** (the same on the interpreter, wasmi and wasmtime): `random`, `find`,
  `traits_near` (a mistake), `swap_parts` and `release_upgrade`. `random_undrawn` is
  gone. `saved` and `fault` now show the version key.
- **Docs.** [Writing a host](../hosts.md) (the guest table, "Finding carriers", "Random
  numbers", the swap rule, "Releases and upgrades", what a data-only host can't do), the
  toy's README, the P0982, P0986, P0989 and P0964 to P0974 catalogue entries,
  `reference/items.md`, and `decisions.md` (the saved-state and upgrade entries, with
  their conformance proofs).

**Calls made overnight.**

1. **`find` is its own object** (`guest.find.all`, `guest.find.near`). `instances.all`
   moved there with no alias, because finding isn't keeping copies: a host of
   singletons finds too.
2. **Finding by trait by distance stays refused** (`Lack::TraitsNear`). `guest.mods.things`
   lists what offers a trait, not where it is. Lifting it needs a `things_near` member,
   and no host asks for one yet.
3. **`random` passes the site unmixed.** The host knows which mod draws, so it mixes its
   own seed. The toy's draw ignores the subject, since it has one carrier.
4. **A struct is carried field by field, and an enum by its case's name, in one record
   format.** A plain case writes no values, so a case that gains values is the same
   type, and its values start again. A saved type key is the kind and the name: a struct
   renamed is a new type unless it says `was`.
5. **Lists and maps stay whole.** Their items are in the cell codecs Manifold's engine
   shares. Carrying their items by name would change Manifold's bytes, so it waits for a
   format change on both sides.
6. **The state magic is bumped** (`patina-state 3`), with no reader for 2. Old state
   reads as none, and every var starts again, once (no compatibility before launch).
7. **One saved part per unit**, its `local_id` the unit's snake name and its members the
   persisted vars. Its kinds use the core's words, so the db's `reload::check` compares
   them as it does Manifold's.
8. **The version is kept in the host's own store**, under `<unit>--version`, a key no var
   can have. This needs no new member and no new WIT. A store that keeps no version is a
   new game, not an old copy, so its upgrade doesn't run.
9. **Upgrades run only on singleton hosts with `persist`.** A host of instances keeps each
   copy's bytes itself, with no per-release store, so `Lack::Upgrades` stays for it.
   A unit that marks no persisted var also gets P0986
   (`patina_sema::limits::keeps_nothing`). That rule applies only when the host's
   `Persisted` setting isn't `Any`, so Manifold's checks are unchanged.
10. **An old field of a type the store doesn't keep reads as none.** The toy's store
    keeps ints, so P0971 and P0973 keep "no toy example".
11. **A swap carries by name, never through an upgrade.** Only what the store keeps
    crosses a release. A swap is the same build line, running.
12. **`release` is a plan step** beside `swap`, and the conformance harness builds each
    version against the ledger of the versions released before it. A swap records
    nothing in the ledger.

**Deferred, with a plan: conserved amounts and kept unique values (P0983, P0985).**

Both are values the host keeps by id, outside the module's bytes: Manifold's engine
keeps an amount's count, and a unique value, by the holder's lasting id. The IR already
has the operations (`Inst::Conserved`: `Mint`, `Take`, `Put`, `ValueOf`, `Split`,
`Merge`, `Burn`, `HeldValue` and the `*At` forms), and the interpreter keeps them in
`ConservedCells`. A generic backend needs these:

1. **`guest.ledger` in `host.json`, with a WIT interface `ledger`:**
   `mint(kind, count) -> held`, `take(cell) -> held`, `put(cell, held)`,
   `value(cell) -> s64`, `split(held, count) -> result<held>`, `merge(held, held) -> held`,
   `burn(held)` and `held-value(held) -> s64`. A cell is a string key, `<Unit>.<var>`, or
   `<Unit>.<var>/<key>` for the `*At` forms. A held value is a handle that lives for one
   run.
2. **Runs as transactions.** `ledger.begin()` at the start of a run, and at its end
   `ledger.end(keep: bool) -> bool`. It answers false when the run still holds a value
   (unbalanced), and the backend then fails the run. A failed run, or a `fails` call,
   restores the cells. This is the same "kept only when returned" rule the generic backend
   already follows for vars (`around_kept_if`), so `fails` nests as a save point
   (`ledger.mark() -> u32`, `ledger.undo(mark)`).
3. **Unique values** are kept the same way: a `sole` value in a var is a ledger cell with
   count one and its plain fields in the module's bytes. Lift P0985 for
   unique-holding vars when `guest.ledger` is declared, and keep it for other types the
   backend can't keep.
4. **Limits.** `Lack::Conserved` and the unique half of `Lack::KeptVars` lift when
   `guest.ledger` is declared. Without it, P0983 and P0985 stay.
5. **The toy.** A `BTreeMap<String, i64>` ledger, with a held list per run, on all three
   tiers. Conformance: mint and put; a split that fails; a `fails` call that undoes a
   take; an unbalanced run refused; a kept `sole` value across runs and a swap.
6. **Size.** About the size of stage 18's call ABI: a WIT interface, a lowering for each
   op, undo nesting with `fails`, and three runners. That is why it was left for its own
   stage rather than half built here.

**Verified.**

- **Rebased onto Lane B's integration** (`8657d60b`). One conflict, in the toy's
  conformance harness: it keeps stage 19's build against the release ledger and Lane
  B's `front::FILE` path. Two things needed the roles:
  - the toy's `Vec3` now plays the `place` role, which `within:` and `of:` read;
  - `patina-ir`'s `proofs_kept` copies the toy's profile, so its copy now names the
    toy's `Vec3` and direction members. The toy's `Spot` was left out there, because the
    test's `Thing` is its one carrier.
- **Core `cargo test --workspace`:** 562 passed, 0 failed, across 111 test binaries
  (560 after Lane B's integration).
  - The first run stopped on `proofs_kept`, the profile copy above. After the fix it
    ran in full, with `--no-fail-fast`.
  - The toy's conformance, reference, decisions, `mods` and CLI targets ran first, while
    iterating.
- **The oracle**, once at the end. Manifold's CLI was built on the linked core and
  compared against `baseline-7f714520.json`: no difference in 261 cases. The engine
  input is `engine-interop` at `5641d256d5`, whose change on the baseline's input is the
  pins, so the record names a different engine and nothing else.
- **Clippy `-D warnings --all-targets`** on patina-toy, patina-link, patina-interp,
  patina-host, patina-sema and patina-ir's tests; `cargo fmt`, `split_tests.py --check`
  and `git diff --check`: clean.
- **Bevy.** Its `host.json` moves `instances.all` to `guest.find.all`. On the linked
  core, Rust 1.97.1: 24 tests passed (3 ignored), and clippy was clean. Its pin moves to
  this stage's head.
- **Manifold** uses none of what changed: no `host.json` `guest` section, no
  `patina_link::state`, `carry` or `generic`, and no `Lack` match. It isn't re-pinned.
  The oracle covers its compiles.
- Nothing is pushed.

### Stage 19b: conserved amounts and kept unique values on generic hosts (2026-12-08)

Stage 19's deferred item, built to its plan with the differences listed under the calls.
A data-only host that names a ledger in `host.json` (`guest.ledger`) keeps conserved
amounts, and the unique values its vars keep, and the checker no longer refuses them
there (P0983, P0985). A host that names none refuses them as before.

**What was built.**

- **The ledger interface** (`patina_link::generic::ledger`). `guest.ledger` names a WIT
  interface (`"toy:host/ledger"`) whose ten functions have fixed names and shapes,
  checked when the host loads like any member: `begin`, `end(keep) -> bool`,
  `mint(kind, count, reason) -> held`, `take(handle, cell, count) -> option<held>`,
  `put(handle, cell, held)`, `value(handle, cell) -> s64`,
  `split(held, count) -> option<held>`, `merge(into, other)`, `burn(held, reason)` and
  `held-value(held) -> s64`. A host whose interface has the wrong shape is refused when
  it loads.
- **The lowering.** Each `Inst::Conserved` op becomes a call of the interface. A cell is
  named `<Unit>.<var>`, or `<Unit>.<var>/<key>` (`…/<key>/<field>` for an amount inside
  a struct a map keeps) for the `…At` forms; the name goes in as a data segment, and
  the `…At` forms build it in small glue functions (`patina.ledger.*`). `take` and
  `split` read their `option` from the return area, and a none is the op's failure, as
  it is for the interpreter's `ConservedCells`.
- **Runs as transactions.** `around_kept_if` begins one before the run's code, and ends
  it after the handlers of what the run raised and before its vars are kept; a run that
  isn't kept ends it undone. Each `Inst::RunBegin`/`RunEnd` (a call that can fail) is a
  transaction inside it, ended with whether it failed, so a failed call between mods
  undoes only its own part. The outermost end answers false when the run still holds a
  value: the host has undone the run, and the module traps. A run that traps is the
  host's to undo.
- **The limits.** `Lack::Conserved` (P0983) and the new `Lack::KeptUnique` (P0985's
  unique half) are filled by `!guest.ledger`. With a ledger, `kept_between_runs` keeps an
  amount as a var's own value or a map's value, and a unique struct in a map's entry;
  without one it keeps what it kept before. A trait value is never kept (P0985 on every
  data-only host). `patina_link::state::check` agrees with the checker.
- **The interpreter tier** gains `Stub::ledger`, a hook that answers `Inst::Conserved` in
  place of its own `ConservedCells`, so a host's interpreter keeps amounts in its ledger.
- **The toy.** `stock` is its conserved kind (`stock Coins`), `StockError` plays
  `conserved_error`, and `src/run/ledger.rs` is its ledger: cells by name, held values by
  handle, and a copy at each `begin` that an undo puts back. All three runners
  (interpreter, wasmi, wasmtime) answer from it; among several mods a cell is named by
  its mod (`bank::Bank.vault`). A transcript ends with a `ledger <cell> = <n>` line for
  every cell that holds something. The interpreter tier's swap now carries a map of plain
  keys and values (`swap::map_rows`), which `sole_kept.pta` needed.
- **Conformance** (the same on the three runners): `core/stocks.pta` (mint, split,
  merge, burn), `core/stock_undone.pta` (a failed call puts back its take, a split of
  more than a var holds fails, map entries as cells), `core/stock_lost.pta` (a run that
  ends holding a stock is undone and faults), `core/sole_kept.pta` (a `[int: Key]` and a
  map of structs holding stocks, kept across runs and a swap), and `mods/stocks.pta`
  (a bank and a shop hand stocks across a call; a failed purchase is undone in both
  mods, the bank's part with it). `core/mistakes/sole_kept` became the program above,
  and `core/mistakes/trait_kept` is P0985's example now.
- **Docs.** `hosts.md` (the guest table's `ledger` row, a new "Conserved amounts: the
  ledger" section, the can't-do list), the catalogue's P0983, P0975 and P0985,
  `reference/unique.md` (a toy stock example), the toy's README (section 12), the status
  page, and a `decisions.md` entry with its proofs (`decision-proofs.md` regenerated:
  150 entries, 145 proved).

**Commits.**

- `bac40961` generic: a host's ledger keeps conserved amounts and kept unique values
- `149cc877` toy: a ledger for stocks, the same on its three runners
- `b5cd7e46` docs: the ledger in hosts.md, the catalogue, unique.md and the toy's README
- this log entry

**Verified.**

- **Core `cargo test --workspace`**, once at the end: 564 passed, 0 failed, across 111
  test binaries (562 after stage 19). Before it, while iterating: the toy's conformance
  (2 targets), `mods`, `decisions`, `reference` and the rest of its targets, and
  `patina-link`'s `generic_limits` (6, two new: a ledger lifts both lacks, and a ledger
  of the wrong shape is refused when the host loads).
- **The oracle**, once at the end. Manifold's CLI was built on the linked core
  (`tools/link-core.sh`, then `--off` with its `Cargo.lock` put back) and compared
  against `baseline-7f714520.json`: no difference in 261 cases. The engine input is
  `engine-interop` at `10a5124188`, so the record names a different engine, and nothing
  else differs: Manifold's hosts link with their own backend and name no ledger.
- **Clippy `-D warnings --all-targets`** on patina-link, patina-sema, patina-host,
  patina-interp and patina-toy; `cargo fmt --all`, `split_tests.py --check` and
  `git diff --check`: clean.
- **Manifold** uses none of what changed (no `guest` section, no `patina_link::state`,
  no `Lack` match, no `Stub` or `Guest` literal), and **Bevy**'s `host.json` names no
  ledger, so it keeps P0983 and P0985 as before: neither ran its tests or moved its pin.
- Nothing is pushed.

**Calls made overnight.**

1. **The interface's shape.** Ten functions with fixed names, so a host writes one WIT
   interface and names it once, rather than mapping ten members. `take` and `split`
   answer `option<u32>`: a none is the op's own failure (`StockError.not_enough` on the
   toy). The IR's `busy` failure is never answered by the generic backend: a host that
   can be busy answers none and the script reads it as not enough. `merge(into, other)`
   answers nothing, unlike the plan's `-> held`: `into` stays the handle.
2. **`mint` and `burn` pass the kind and the reason**, for a host that audits them. The
   toy ignores both, and its transcripts don't show them.
3. **Nested transactions, not marks.** The plan's `mark() -> u32` and `undo(mark)` became
   `begin` and `end(keep)` nested: a call that can fail begins one and ends it with
   whether it failed. It is one pair of functions for both levels, and a host keeps a
   stack.
4. **Every run on a host with a ledger is a transaction**, and every call that can fail
   one inside it, even in a mod with no stock ops: a mod between two others may fail a
   call that took from a third, and only a transaction at its own call undoes that part.
5. **The run ends after the handlers of what it raised and before anything is kept.** A
   handler's moves are part of the run; ending before the vars are kept means a run that
   would lose a value keeps nothing. The module traps on a false end; the host has
   already undone the run, and treats the trap as it treats any.
6. **Cells are named by the module**, `<Unit>.<var>[/<key>[/<field>]]`, plus the run's
   handle (0 on singletons). The host keeps each mod's cells apart; the toy writes
   `mod::cell` among several mods.
7. **A sole struct of plain fields gets no count-one cell.** The brief said "a
   sole/unique value is a ledger cell of count 1". The lowering's `unique_parts` already
   gives such a struct no unique part: the checker alone keeps it whole (P0721, P0722,
   P0706), its fields are bytes the module keeps, and only the amounts inside it are
   cells. A count-one cell would change the shared lowering and Manifold's compiled
   bytes for no rule it doesn't already hold. P0985's unique half is still lifted only
   with a ledger (`Lack::KeptUnique`): what the checker conserves within a run, the
   ledger's transaction keeps across one (a failed run puts back the amounts in it).
8. **An amount is kept only as a var's own value or a map's value.** `Coins?`, `[Coins]`
   and nested maps are refused earlier by the checker (P0407) on every host, so the
   ledger needs no cell for them.
9. **The toy undoes with copies**, the plainest undo for a small ledger; `hosts.md` says a
   host with a large one keeps a journal.
10. **The interpreter hooks the world** (`Stub::ledger`) rather than running the
    backend's glue, so it stays an independent tier that the other two are checked
    against.
11. **`stock` isn't reserved.** Reserving it would make it a word no script may name
    (P0101), which broke two programs that name a var `stock`; a kind's word needs no
    reservation to be read.

**Deferred.**

- **Moving cells when a swap renames or drops a var that keeps an amount.** The cell stays
  under the old name: kept, not lost. The core's save check refuses dropping one
  (P0975), but the toy's conformance swaps carry by name and run no save check. A swap
  would hand the ledger the old and new names, as it carries the vars.
- **Unique host types with counts** (a unique value the host makes, not a struct): no
  data-only host declares one yet.
- **P0985's unique half has no toy example**, since the toy keeps a ledger; P0983 has
  none for the same reason. The second test host the status page plans (a profile with
  no ledger) would give both.

### Stage 23: the interop leftovers (2026-12-08)

The interop items deferred since stage C of the
[mod-interfaces proposal](2026-12-07-mod-interfaces.md#deferred). Each is closed or left
with a written plan. Three repositories: the core (`exp/agnostic-s23`, rebased onto stage
19b's `8c0dc501`), the engine (`exp/agnostic-interop`) and Manifold (`patina-manifold-laneb`).

**What was built.**

- **What another toolchain's interface may declare (core).** It now reads as Patina's
  where the host keeps the promise:
  - a function marked `@waits`. P0236 is retired. A host whose calls between mods can't
    pause refuses the dependent's call (P0980 on a data-only host; stage 20 lifts it), so
    the callee's producer doesn't matter;
  - conserved kinds, amounts, and the host's own unique values (Manifold's item stack);
  - a unit that offers a trait. `foreign::offers_of_units` runs the checker's own offer
    rules (`items::check_traits`, P0425 to P0428) over the declared units, and P0237
    names a trait function with a default that the unit doesn't declare.

  Still refused:
  - a unique struct, or a function that takes or gives one (P0235, now "declares a unique
    struct");
  - a struct that offers a trait (P0237, now "offers a trait it can't keep");
  - code (P0239).

  The catalogue entries, [Interfaces](../reference/interfaces.md) ("What another
  toolchain may write"), [Value encoding](../reference/value-encoding.md) ("Any producer
  may take or give one"), [Writing a host](../hosts.md) and `decisions.md` say so, with
  proofs.
- **Trait shapes (core).** `patina_wire::signature::TraitShape` builds a trait's shape
  text and its two hashes. The shape text is each function's signature and `;`, then
  `event name;` or `event name(types);`. Manifold hashes the shape alone; a data-only
  host's find hashes `<key>#<shape>` (`keyed_hash`).
  - The generic backend's find id is built with it (`generic::calls::find_id`). A
    no-values event is now `event x;` there, as it is on Manifold (it was `event x();`).
  - [Signatures](../reference/signatures.md#trait-shapes) gains the rule and two pinned
    hashes, and links Manifold's call ABI.
- **Engine: functions that wait.** A `#[pub_fn]` returning `calls::Answer<R>` (or
  `Result<Answer<R>, E>`) may wait.
  - `Answer::Later(task)` hands the call to a task: the macro calls `wait-in`.
  - The records say `waits`, and the interface marks the function `@waits`.
  - The task finishes the call typed, with `calls::finish_returned` or `finish_failed`.
  - `call-provider`'s `slow_add` is now one (it was over raw bytes), and
    `mod_calls_e2e`'s waiting tests pass unchanged.
- **Engine: events.** `#[pub_event(Component)]` goes on a `Wire` + `Spell` struct.
  - Its name is `EVENT`, `<component key name>.<event>`, as a Patina mod raises its
    unit's events.
  - `raise(entity)` calls `messages.raise`, public.
  - `cargo mod build` writes it into the component's declaration:
    `pub event slowed(n: int)`.
  - The interface records are version 2 (`waits`, `events`).
- **Engine: the host's value types.** `cargo mod bindings` writes
  `src/bindings/host.rs` (`cargo_mod::host_types`) from Manifold's prelude.
  - Each type is written by its role, never its name: carrier, narrowed carrier,
    placed, a crossing handle, asset, or a flat layout with a `wire`.
  - Each implements `Wire` by hand and spells itself as its prelude name.
  - A bound mod's `Vec3` resolves to `host::Vec3`. A `#[pub_fn]` taking one spells it
    `Vec3`, which the writer reads as a host type.
  - A unique layout and a handle that doesn't cross get none, and a declaration that
    names one is left out, named.
- **Engine: grading a Rust release.** `cargo mod publish` builds the mod, then grades
  `cargo_mod::release` (the component's interface section and its public data keys)
  against `.patina/interface.pta`.
  - The record is the one `patina publish` keeps.
  - Grading uses `patina_sema::grade` in Manifold's words. The data keys are read by the
    same `patina_manifold::assets` readers the Patina driver uses.
  - A version that understates the change is refused before anything is published.
  - The record is written after the `.mod` is.
- **Engine: the call ABI.** `docs/architecture/call-abi.md` is the ABI as built, for any
  toolchain. It covers:
  - the id texts and the declarations;
  - the imports and the export;
  - Manifold's value rows and spellings;
  - waits step by step;
  - trait shapes, events and amounts;
  - the interface section and the limits.

  `rust-and-patina.md`, `mod-calls.md` and the typed-calls spec (a "Stage 23" section and
  a stage-log entry) are updated.
- **Manifold.** `crossmod.rs` gains
  `w_a_rust_mods_function_that_waits_and_its_event_are_read_as_patinas`: an interface
  as `cargo mod build` writes it, with `@waits`, a host type and an event. A Patina mod
  calls the function and hears the event, clean, and declares the use. The errors
  README is regenerated, and the core pin moves to this stage's head.

**Calls made overnight.**

1. **A wait is the host's to allow, not the producer's.** The checker can't see how a
   callee waits, only that it does, and the caller waits the same way for any callee.
   So `@waits` from any producer reads as Patina's. A host that can't pause calls
   between mods refuses where the dependent calls (P0980), which is where stage 20
   lifts it.
2. **What the host keeps may cross from anyone; what only the checker keeps may not.**
   An amount and the host's unique value are handles into the run's ledger, which
   refuses an unbalanced commit and an unknown handle, so another language can't break
   their rule. A unique struct's rule is kept only by the Patina checker in the bodies
   that hold it, so it stays P0235.
3. **A foreign unit may offer a trait, and declares every function the trait promises.**
   A default is Patina code, which another toolchain's mod can't run, so a unit that
   relies on one is refused (P0237) rather than answering calls it can't serve. A
   struct's offer stays refused: a trait value's functions are served through Patina's
   trait-value table.
4. **The shape text is one rule in the core,** and each host picks its hash: Manifold
   hashes the text alone, and a data-only host hashes `<key>#<text>`. The no-values
   event is `event x;` everywhere, so both hosts hash the same text. It was `event x();`
   on the generic host only.
5. **A waiting Rust function is told by its type, `Answer<R>`,** not by an attribute
   argument: what the function returns is what it does. `Answer<R>` spells as `R`,
   because a signature doesn't say whether a function waits; the `@waits` mark does.
   `finish_returned` and `finish_failed` are typed; `finish_waiting` stays for raw bytes.
6. **An event is a struct whose fields are its values,** as a call's arguments are a
   struct's fields. The raise name is the component's key name, then the event's
   (`purse.slowed`), the name a Patina mod raises its unit's events by. The raise is
   always public: a `#[pub_event]` is a `pub event`.
7. **Data keys aren't in the interface section.** A dependent's checker reads a
   dependency's data keys from its own folder, whoever built it, so a second copy in the
   section could only disagree. They are in the release record, where grading reads
   them.
8. **Host value types come from the profile's roles,** through Patina's Manifold prelude
   (`patina_manifold::bindings::prelude`). Its `Fail` cases are the engine's fail codes
   (`manifold_ai::api::trace::FailCode::ALL`), as `contract-describe` lists them.
   patina-sema, patina-manifold and patina-wire become cargo-mod dependencies, in the
   build-only binary too: `cargo mod build` writes bindings.
9. **A capitalised bare name in a Rust spelling is a host type** (`Vec3`). The writer
   doesn't check it; the Patina side does, against its prelude.
10. **`cargo mod publish` grades only what it builds.** A component another toolchain
    built (`--component`, as `patina publish` packs) was graded by that toolchain.
    `.patina/interface.pta` under `tools/test-mods/` is gitignored, because test mods are
    published by tests and never released.
11. **The call ABI lives in the engine** (`docs/architecture/call-abi.md`), beside the
    WIT it describes. The core's Signatures page links it.
12. **The engine's pins stay at core `8657d60b` and Manifold `3dbc95f`.** Manifold
    `3dbc95f` pins `8657d60b`, and pinning the engine's patina crates to another core
    would put two patina-sema copies in one build. Nothing in the engine's tests depends
    on the core's stage 23. The engine moves with the next Manifold pin.

**Deferred, each with its plan** (the mod-interfaces proposal's Deferred section):

- **Conserved amounts and traits written from Rust.** The core reads both from any
  producer.
  - *Amounts:* an `Amount<K>` type over a held handle, whose spelling is `amount <kind
    key>`.
  - *Traits:* records of a trait's functions, so the writer can say `pub trait` and
    `: Trait`.
- **A Rust mod hearing another mod's events through its bindings:** a handler scope and a
  typed decoder for each `pub event`.
- **`manifold.debug` line tables for a Rust trap:** the typed-calls spec's plan (DWARF
  `.debug_line` via `gimli`, line tables for the mod crate only), not built.
- **`patina-wire` from crates.io:** the owner's.
- **The Patina fixtures.** `contract-fixtures/build-patina.sh` pins Manifold `904a57d`,
  which reads `call-provider`'s new `@waits` as P0236. The checked-in fixtures don't call
  `slow_add` and are unaffected. A rebuild needs a Manifold built on this core.
- **The event end to end on the engine.** `mod_calls_e2e`'s world installs no script
  port, so `slow_add`'s raise is refused there and logged, and the call goes on. A Patina
  handler hearing a Rust mod's event on the engine needs a rebuilt Patina fixture (above)
  and the port in the test's world. The checker's side is proved in Manifold's
  `crossmod.rs`.

**Commits.**

- Core:
  - `f2d8bb53` "Another toolchain's interface: waits, conserved amounts and unit offers
    read as Patina's";
  - "Stage 23 log, status and the mod-interfaces proposal" (this entry, the proofs
    table regenerated after the rebase).
- Engine:
  - `5641d256d5` (pins at core `8657d60b` and Manifold `3dbc95f`);
  - `10a5124188` "Rust mods: functions that wait, events, the host's value types and
    release grading".
- Manifold: one commit, which pins this stage's head and adds the cross-mod test and
  the regenerated errors README.

**Verified.**

- **Core:**
  - while iterating: patina-toy's `interfaces` (18), `cli`, `reference`, `decisions`,
    `mods` and `conformance`, and the crates' own tests;
  - at the end, `cargo test --workspace` (on `8c0dc501`): 570 passed, 0 failed,
    across 111 test binaries;
  - clippy `-D warnings`, `cargo fmt`, `split_tests.py --check` and `git diff --check`:
    clean.
- **Engine** (targeted only):
  - `cargo test -p manifold-server-state --test suite -- mod_calls`: 17 passed, 1
    ignored (the cost measurement). Both e2e files, with `call-provider` and
    `call-patina` rebuilt;
  - cargo-mod `--lib`: 95 passed, among them `host_types`, `release` and the writer's
    `@waits` and event tests;
  - cargo-mod `--bins`: 28 passed;
  - clippy `-D warnings --all-targets` on cargo-mod (also `--no-default-features`), the
    substrate, the macros, mod-core, `call-provider` and `call-patina`: clean;
  - `check-standalone-locks.sh`, `docs-site/build.py --lint`, `audit-docs.py --check`,
    `check-guest-crates.py` and `git diff --check`: clean.
- **Manifold** (linked to this core): db-tests `reference` (regenerated) and `crossmod`
  (38), patina-manifold's `sema_grade` (17), and the `patina` driver's `crossmod_driver`
  (4) and `publish_driver` (12).
  - `patina interface check` reads `call-provider`'s generated interface (`@waits`, the
    event) clean.
- **The oracle** (Manifold linked to this stage on `8c0dc501`,
  `PATINA_MANIFOLD_ENGINE` at `exp/agnostic-interop`): no difference in 261 cases
  against `baseline-7f714520.json`. The engine input moved to `10a5124188`, so its
  records aren't compared.
- Nothing is pushed.

### Stage 20: what mods share on a data-only host (2026-12-08)

The lacks a data-only host had between mods, lifted where the host declares what they
need, with the audit's D2 and D3 folded in (`patina-audit-2026-12-08/REPORT.md`). Built
on stage 23 (`cf79c52d`), onto which the work was rebased before the final test run.

**What was built.**

- **Another mod's events (P0984 lifted).** `guest.mods` gains `raise`, an import, and
  `hear`, an export, both `func(event: u64, handle: u64, payload: list<u8>)`.
  - A `pub` event of a `pub` attached unit is told: its id is the FNV-1a hash of
    `<mod>::<Unit>.<event>`, its values patina-wire 1 bytes.
  - Each mod's call table lists the events it tells and those it hears, each with the
    hash of `TraitShape`'s event text, so the router refuses a hearer built against
    another shape and knows who hears what (`Router::hearers`).
  - The raising mod's own handlers hear the event inside its run. The host hands it on
    after the outermost run, in the order raised, to every other mod that hears it,
    each a run of its own.
  - The interpreter tier, the build and the toy share one reading of what crosses
    (`event_table_lines`). `conformance/mods/events.pta`.
- **A dependency's function that waits (P0980 across mods lifted).** `guest.tasks`
  gains `signals`: `send(key, payload)` and `listen([handle,] keys)`, imports, and
  `deliver([handle,] key, payload)`, an export. `Lack::ModCallWaits` is lifted by it,
  and fits stage 23's refusal: the dependent's call is refused where it is made, with
  P0980, on a host without signals.
  - The call goes through `call` and `serve`, its signature marked as waiting. The
    callee starts the function's task (`F~begin`) and answers at once with the key its
    result will come on: `answer_key(unit, task, handle)`, FNV-style, the top bit set
    (the handle is 0 on a host of singletons).
  - The caller's paused call waits on the key (`ON_SIGNAL`, `TAKE_SIGNAL`, which share
    the event waits' list). The module tells `listen` the keys its tasks wait for at a
    run's end when they changed, and after every load.
  - The task's last step (`patina.waits.finish.<F>`) works the key out again from the
    task it is in (`CURRENT_TASK`, the record the pass resumes) and sends the result.
    The host hands it, after that run, to `deliver`, which wakes the paused call as an
    event would.
  - `conformance/mods/wait_call.pta` (two calls in flight, a reload between) and
    `wait_call_cancel.pta`.
- **D3: a mod with a waiting `pub fn` builds among several mods.**
  `patina.waits.finish.<F>` is always provided, and does nothing where no one waits on
  the answer. `conformance/mods/wait_alone.pta` is the audit's `l10b`; `wait_call.pta`
  is its `l10`, which now runs (and is refused with P0980 on a toy without signals:
  `mods_and_files.rs`, `interfaces.rs`).
- **D2: a call into another mod is part of the caller's run.** `decisions.md`
  (Failure) says a function that fails leaves no trace of everything it called;
  stage 18 had made a call "a run of its own: kept when it returns". Now:
  - every run is a transaction the host sees, and so is each call that can fail and
    each served call;
  - before the first call into a mod within a transaction, the host keeps the mod's
    state, the store and the outbox's length; when the transaction is undone, it puts
    them back. A kept transaction gives what it kept to the one around it, which keeps
    its own older copy. A run that faults undoes them all;
  - the toy does this on its three runners (`src/run/entered.rs`): `save-state` and
    `load-state` on the built tiers, a copy of the world on the interpreter;
  - `conformance/mods/fails_after_call.pta` is the audit's `l17b` (now `= 10` from a
    kept call after the undone one; the undone call's event is never heard),
    `acts_undone.pta` its `l17` (`= 1`), and `fault_after_call.pta` a run that faults
    after a call (the callee's saved var is put back).
- **`guest.transactions`.** The ledger's `begin` and `end` became their own
  declaration: an interface of `begin: func()` and `end: func(keep: bool) -> bool`.
  The ledger keeps its eight ops on amounts. A host that names `guest.ledger` or
  `guest.mods.call` must name it, or it doesn't load. The toy's WIT gains
  `interface transactions`.
- **Docs.** `hosts.md` gains "Runs as transactions", "Events between mods" and "Waiting
  calls between mods", the guest table their fields, and the can't-do list its new
  conditions. The toy README's section 10, which said a call was "kept when it
  returns", now says a call is part of the caller's run, and covers events, answers
  and transactions. P0980's catalogue entry tells the cross-mod case; P0984's already
  linked "Events between mods". The status page lists the stage.

**Calls made overnight.**

1. **Events between mods are handed on after the outermost run**, in the order raised,
   each delivery a run of its own; what those raise joins the back of the queue. A
   hearer can then call back into the mod that raised the event, which is no longer
   running, and no run is ever re-entered.
2. **Answers between runs are a `guest.tasks` member (`signals`), not a `guest.mods`
   one.** Sending on a key and listening for it is how any paused call could wait on
   another run, not only another mod's: the deferred waits on another carrier reuse it.
3. **An answer's key has the top bit set, and an event's wait key never does.** One wait
   list holds both, and `listen` tells only the answer keys.
4. **The callee keeps no table of the calls it owes.** The key is recomputed from the
   unit, the task and the handle when the task finishes, so a save holds nothing new and
   a reload keeps both sides' paused calls as they are.
5. **A cancelled caller leaves the callee's task running.** A function that waits can't
   fail, and a cancel across mods would be a new channel. Its answer finds no one
   listening, and the host drops it.
6. **The host undoes a callee, not the guest** (D2). Only the host reaches every mod, so
   the caller's module can't undo the callee's state. The transaction the ledger
   already had was the place: the host keeps a copy of each mod at the first call into
   it within a transaction, as the toy's ledger keeps a copy of its cells. This
   replaces stage 18's "a run of its own: kept when it returns", as decisions.md asks.
7. **Transactions are their own declaration, required by a ledger and by calls.** Begin
   and end are about runs, not amounts, and a host with calls between mods needs them
   with no stocks at all. A host without them can't undo a callee, so naming
   `mods.call` without `transactions` is a load error, not a lack the checker refuses.
   No old `ledger.begin` is kept: nothing outside the toy declared a ledger.
8. **What an undone transaction sent is cut from the outbox**, back to its length at the
   transaction's begin. Nothing is handed on during a run, so that length stays valid.
9. **The interpreter puts an undone world back when its runner next reaches it.** The
   world's host hook can't reach the other worlds, so the store and the outbox are put
   back at once, and the world just before the runner next routes a call or starts a
   run. Nothing else reaches a world in between.
10. **On wasmtime, a run that faults puts back the store but not the mods' states.** A
    component instance a trap went through can't be entered again, and a plan ends at a
    fault, showing the store after it. A real host makes a new instance from what it
    kept.

**Deferred, with a plan.**

- **Waits on another carrier's events and waiting calls onto another carrier (P0980,
  P0981), and starting or emitting inside a call onto another carrier (P0990 at
  link).** All three fall out of this stage's machinery once a call onto another
  carrier goes through the host as a call between mods does:
  - `call` and `serve` with the target handle, the router keeping running-ness by mod
    and handle rather than mod alone;
  - the callee is then a run of its own on its handle, with its own tasks and event
    queue, inside the caller's transaction, so `start` and `emit` there are ordinary;
  - a waiting call onto it answers with a key, as between mods;
  - a wait on its event listens for a key made of the handle and the event, which the
    host hands on when the event is raised (the event's `raise` then names the handle).

  The toy keeps one copy of each actor, so it has no other carrier to show them on; the
  proof wants the test host of instances (`hosts/toy/README.md` section 6) running mods
  together, and Bevy. That is a stage of its own.
- **Transactions on Bevy and Manifold.** Neither declares a ledger or calls between
  mods on the generic backend, so neither changes. Bevy names `guest.transactions` when
  it runs several mods together; Manifold's backend has its own call ABI.

**Commits** (on `exp/agnostic-core`, on `cf79c52d`):

- `509a20b8` "link: events between mods (raise and hear) and the signals a host
  declares";
- `1d87c8f7` "toy: mods hear each other's events, the same on its three runners";
- `cb7ec623` "link, toy: another mod's function that waits, called where the host
  carries answers";
- `7b446bf2` "toy: a call into another mod is part of the caller's transaction";
- `fdb0d18f` "host, link: runs as transactions are their own guest declaration";
- `aad1851e` "docs: events, waiting calls and transactions between mods on a data-only
  host";
- "Stage 20 log" (this entry).

**Verified.**

- **Core:**
  - while iterating: patina-toy's tests (`mods`, `mods_and_files`, `interfaces`,
    `conformance`, `reference`, `cli`), patina-link's and patina-host's;
  - at the end, `cargo test --workspace` (on `cf79c52d`): 572 passed, 0 failed, across
    111 test binaries (570 at stage 23);
  - clippy `-D warnings --all-targets` on patina-host, patina-link, patina-sema,
    patina-interp and patina-toy, `cargo fmt`, `split_tests.py --check` and
    `git diff --check`: clean.
- **The oracle**, once at the end. Manifold's CLI was built on the linked core and
  compared against `baseline-7f714520.json`: no difference in 261 cases. The engine
  input is `engine-interop` at `10a5124188`, so the record names a different engine and
  nothing else.
- **Manifold and Bevy** use nothing that changed (no `Guest` literal, no `Lack` match,
  no `generic::events` or `calls` item), so neither is re-pinned or tested. Manifold's
  checkout was fast-forwarded to `d6f9743` for the oracle build.
- Nothing is pushed.

### Stage 22: the second test host, and the catalogue's examples on it (2026-12-08)

The status page's first deferred item: a second data-only test host on the generic
backend, so the error catalogue's codes that the toy can't show build on a real host.
The status page counted 76 codes of 274 with no example; the catalogue holds 273, and 72
of them had none when the stage began.

**What was built.**

- **The net host** (`hosts/net`: `wit/net.wit`, `host.json`, `net.pta`, a README;
  `crates/patina-net` gives `NetHost`'s bundle, backend and front end in 82 lines). It declares, through its profile only, what the toy doesn't:
  - `part`, an attached kind whose receiver is `node`: a copy of each part on each node
    (`guest.instances`), so code reaches another node's parts and adds one;
  - `slot` (per handle), `table` (records in a folder), `credit` (conserved);
  - the modifiers `local` (a side), `shared` (replication, with audiences `owner` and
    `viewers`), `ahead` (rollback on `press` and `release`), `adds` (a summing case),
    `either` (a list of refs of which one is enough) and `sole` (a unique struct);
  - the sides `main` and `local`, a `main { }` context, the trigger family `ask`, the
    every-tick form `on beat`, the group kind `crew_kind`, a `Vec3` place, `Node` and
    `Peer` handles, `Batch` called by its type's name, a `Tween` trait the host takes as
    16 bytes, an editor's `Anchor`, a member it only sets (`node.glow`), one it hasn't
    built (`log.keep()`), and input events of an `Action`;
  - `guest.tasks` with signals, `guest.mods` and `guest.transactions`.

  It lacks what the toy has: `print` (its scripts write `log.line`), random numbers, a
  ledger, a store, snapshots and releases, so each "without `guest.…`" refusal has an
  example on a host that really lacks it.
- **The reference test builds a fence on the host it names.** A fence takes `host=net`
  (the toy is the default); ` ```ron mod=<group> file=data/<folder>/<name>.ron ` gives a
  group's data files; `assets=kind:key,…` its asset catalogue and
  `strangers=kind:key@mod` another mod's assets. The index's intro says so, and the
  game-word guard reads `patina-net`.
- **The catalogue: 57 of the 72 codes gained an example.**
  - On the net host (47): P0219, P0223, P0226, P0227, P0406, P0413, P0427, P0441,
    P0467, P0478, P0494 to P0497, P0507, P0509, P0512, P0513, P0602, P0604, P0606,
    P0610 to P0620, P0631, P0632, P0830, P0844, P0851, P0853, P0854, P0856, P0905,
    P0909, P0980 (a waiting function called onto another node), P0981 (a wait on
    another node's event), P0982, P0983 and P0988; and P0985's unique half (a `sole`
    struct a var's map keeps).
  - On the toy (10), whose "no toy example" lines were stale: P0220, P0229, P0330,
    P0414, P0701, P0726, P0727, P0910, P0912, P0913.
  - Left (15), each with its reason: the compiler's invariants (P0990, P0991); the
    prelude's own errors (P0801 to P0803, P0823); text that can't hold it (P0100) or
    that no one writes (P0102); Manifold's brains (P0487 to P0489) and a rule only its
    dialect raises (P0514); limits the generic backend's formats never reach (P0971,
    P0973, P0975).
- **Docs.** `hosts.md` lists the net host among the worked hosts; the toy README's
  section 6 names it as a host of instances; the status page has the stage, the counts
  and the deferred item's new state. `decision-proofs.md` was regenerated and didn't
  change (no decision moved).

**Calls made overnight.**

1. **The second test host is a crate and a folder of its own** (`patina-net`,
   `hosts/net`), not a second profile inside `patina-toy`: the toy's runner and CLI stay
   one host's, and the reference test reaches the net host as a dev-dependency.
2. **One host for every concept the toy lacks**, not one per concept. Instances, a
   local side, replication, rollback, records, a conserved kind and input don't
   conflict in one profile, and two fence values keep the catalogue readable. Its words
   are neutral (node, part, slot, table, credit, crew); no role is spelled in Rust.
3. **The net host lacks what the toy has** (print, random numbers, a ledger, a store),
   so the refusals for a missing `guest` member build on a real host rather than on a
   toy with a member cut out for the test.
4. **The every-tick form is `beat`**, since `step` is a word the core reads by
   position, which a profile can't claim.
5. **Ten "no toy example" lines were stale**, the toy could already build them, so they
   got toy examples rather than net ones.
6. **P0467's intro was wrong**: it said a conserved kind's mint, but the code is raised by
   a type called by name (`types.type_calls`) that mints a unique layout. The page's
   text changed; the core's message didn't.
7. **The reasons for P0487 to P0489, P0514, P0971 and P0975 were rewritten**: they
   aren't toy lacks but Manifold's brains, a dialect's rule, and formats the generic
   backend never fills that way.
8. **Mod groups on one page get distinct names** (`shelves-p0610`), since the reference
   test joins every fence of a page's group into one mod.
9. **Goal 2 (waits and calls across carriers) is left as a written plan, not half
   built.** The link's half is clear (below), but the proof the brief asks for, the
   same programs on the interpreter, wasmi and wasmtime, needs a runner of a host of
   instances on all three, which doesn't exist: the interpreter tier is a world of
   singletons, and the toy's runners keep one copy of each actor. Lifting the two lacks
   without that runner would change what the checker accepts on every host with
   instances, unproved. So P0980 and P0981 keep their carrier cases refused, and their
   net examples show that.

**Deferred, with a plan: waits and calls across carriers (P0980, P0981, P0990 at link).**

The link's half, in `crates/patina-link/src/generic`:

1. *A call onto another carrier goes through the host* on a host that keeps instances
   and names `mods.call`. `calls/abi.rs`'s `functions()` lowers the module's own
   `patina.remote.<Unit.fn>`, `remote_wait.` and `remote_answer.` calls (the names
   without `::`) through `call_through`, with the own mod's unit and function ids and
   the target handle, as it lowers another mod's; `serving()` adds the module's own
   remotely called functions to what `serve` dispatches, as `serve-own` lines of the
   call table, which the router routes only from the same mod.
2. `remote.rs` then builds no in-module entry for those, and so neither the guards that
   flush frames nor `Graph::refuse_what_cant_run_inside`: `start` and `emit` run in the
   callee's own run, which is the P0990-at-link refusal lifted.
3. `calls/router.rs` keeps running-ness by mod and handle (`running: Vec<(usize, u64)>`,
   `enter(m, handle)`), so a call onto another node of the running mod is a run of its
   own, inside the caller's transaction (stage 20's `entered`), and a call back into a
   running mod and handle is refused as it is between mods.
4. A host of instances keeps no state in the module between runs (each copy is loaded
   and saved), so a host serves a call into a running mod on another instance of the
   same component: a pool of instances, taken one per nesting depth. This is what lets
   a component-model host re-enter a mod at all.
5. `generic::limits` lifts `CarrierCallWaits` where instances, `mods.call` and
   `tasks.signals` are all declared: a waiting call onto another carrier answers with
   `answer_key(unit, task, handle)` as between mods (stage 20).
6. It lifts `CarrierEventWaits` where instances and `tasks.signals` are declared:
   `paused/waits.rs`'s `ON_EVENT` on an entity other than the run's own pushes
   `carrier_event_key(handle, event)` (FNV-style, the top bit set) and listens on it;
   `TAKE_EVENT` for another entity reads `TAKE_SIGNAL`; and a run whose unit raises an
   event that the program waits on across carriers (a list the link knows statically)
   sends that key with the payload. The host drops a key no one listens for.

The runner's half, in `crates/patina-net/src/run`, one mod on many nodes:

1. A plan header in the toy's style (`// run:`) with `nodes N`, `add <node> <Unit>`
   and the toy's `ticks`, `call` and `fire` taking a node.
2. Three tiers, sharing nothing past the front end: the interpreter with a
   `patina_interp::world::World` per handle and a host hook that routes a carrier call
   to the target's world; wasmi and wasmtime with the instance pool of point 4, the
   host keeping each (unit, handle)'s bytes, wakes and listened keys.
3. `conformance/net/`: a part on two nodes; a waiting call onto another node (two in
   flight, a reload between); a wait on another node's event; `start` and `emit` inside
   a call onto another node; a call that fails after a call onto another node (undone
   with the caller).
4. Then P0980's and P0981's net examples move to the cases still refused (a host of
   instances without `tasks.signals`, a fixture), the net README's lacks lose "waits
   across nodes", and `hosts.md`'s can't-do list loses both carrier lines. Bevy, which
   runs one mod, gains the event waits (point 6) only when it declares signals.

Size: the link's half is a few hundred lines; the runner, about the toy's (2,700 lines
across three tiers). A stage of its own.

**Commits** (on `exp/agnostic-core`, on `e2944cb7`):

- `a9af0df0` "net: the second test host, and the reference's examples built on it";
- `fd97a4a0` "docs: the error catalogue's examples on the net host, and the toy's stale
  lines";
- "Stage 22 log, status and plan" (this entry, the status page and the READMEs).

**Verified.**

- **Core:**
  - while iterating: patina-toy's `reference` (every catalogue example on its host; a
    fence changed to the wrong code fails it) and `decisions`, patina-net's `loads`,
    patina-syntax's `game_words`;
  - at the end, `cargo test --workspace`: 573 passed, 0 failed, across 114 test
    results (572 at stage 20; the new one is `loads`);
  - clippy `-D warnings --all-targets` on patina-net, patina-toy and patina-syntax,
    `cargo fmt --all`, `split_tests.py --check` and `git diff --check`: clean.
- **The oracle**, once at the end. Manifold's CLI built on the linked core
  (`tools/link-core.sh`, then `--off` with its `Cargo.lock` put back) against
  `baseline-7f714520.json`: no difference in 261 cases. The engine input is
  `engine-interop` at `10a5124188`, so the record names a different engine and nothing
  else. No core source changed this stage (a new crate, tests and docs), so cargo found
  Manifold's release build fresh.
- **Manifold and Bevy** use nothing that changed, so neither is re-pinned or tested.
- Nothing is pushed.

### Audit fixes (2026-12-08)

The findings of the independent audit of the core at `cf79c52d`
(`patina-audit-2026-12-08/REPORT.md`, D1 to D36), fixed where the code or the doc was
wrong, each with a conformance program, a catalogue example or a test. D2 and D3 were
stage 20's. Built on stage 20 (`e2944cb7`), then rebased onto stage 22 (`41af42c2`);
the catalogue's conflicts kept both sides (the toy's examples beside the net host's).

**What was fixed.**

- **D5, D6:** a struct with a list field is built in code (only a trait's struct or a
  `ref` comes from data alone, P0433); a struct's field may be optional wherever the
  struct is kept. `struct_fields.pta`.
- **D7, D8:** a swap starts a struct's new field, or a case's new value, at its default,
  on the generic decoder and the interpreter alike; a case or a struct renamed takes
  what was saved under its old name. `swap_renames.pta`.
- **D9, D10:** floats and quantities go in text and strings on every host
  (`patina.rt.float_text`: six places at most, a point always, powers of ten from
  10^12; a quantity in its own unit); a bool still doesn't (P0328). `print` takes one
  string on every host. `text_values.pta`, mistake `bool_in_text`.
- **D11, D30:** a top-level function stands for a closure and may take `..T`.
  `top_level.pta`.
- **D12:** `vault == 10` compares an amount with a number. `stocks.pta`.
- **D13 (doc):** an amount's `mint` takes any `string` reason, as decided [B7,
  corrected to the compiler, 2026-11-20]; only the mint of a host's unique layout, or of
  a type the profile calls by name, takes fixed text (P0467). decisions.md and P0467's
  page say so; the stale "no toy example" lines were stage 22's. `stocks.pta` mints with
  a worked-out reason.
- **D14:** an amount's `destroy()` is P0727.
- **D15, D29:** P0417 catches a private stock in a `pub fn` and a foreign interface
  naming any private type (`interfaces.rs`).
- **D16:** a map that keeps unique or conserved values has `int` keys, now a decided
  rule (decisions.md, types.md, unique.md, P0920's page and its toy example).
- **D17:** the interpreter's front end runs the build's mod passes in the build's order,
  the purity check of structs' functions and the marks check, and is told by the backend
  which host members read (`Front::with_reads`). The bodies the core makes for a held
  call and for a `pub var`'s getter and setter moved from patina-db to
  `patina_sema::made`, which both use, so a `pub var` changed through `needs` runs on the
  interpreter tier too. Every mistake probe now gives the same first error on the build
  and the front end, and no probe the build accepts is refused by the front end.
  Conformance: `pub_var_shared.pta`; mistakes `struct_asks_host`, `mark_in_script`,
  `handler_extra_value`, `trait_fn_waits`.
- **D18:** core messages name things in the profile's words (`holder`, `carrier`,
  `held`, the map keys the host declares) or neutral nouns: P0219, P0317, P0328, P0419,
  P0443, P0447, P0478, P0511, P0513, P0704, P0716, P0903, P0914, P0933, P0938 and the
  struct-field map rule. The reference test checks every diagnostic of every catalogue
  example (498, on the toy and the net host) against a list of Manifold's nouns
  neither host has a word for (`OTHER_HOSTS_NOUNS`), unless the example's own text uses
  the word.
- **D19:** decided below; docs only.
- **D20:** `on every` intervals are folded by the core (`patina_sema::interval`) into a
  time or a count of ticks, given to the host on the handler (`HandlerSig::interval`).
  The toy declares its tick unit `t` and runs a timer every whole count of its ticks
  nearest the interval: `on every 1s` and `on every 1 / rate` run. `every.pta`.
- **D21:** a `wait` written as an operand is P0811 where it is written. Mistake
  `wait_in_expr`.
- **D22:** the generic backend writes a warning's and an error's level on a host's
  one-string print (`warning: `, `error: `); the toy marks each line of a run that
  faulted `undone: `. `hello.pta`, `fault.pta`.
- **D23, D35 (in part):** a fault the code foresaw is said to the host before the trap:
  a new optional member, `guest.fault` (`func(why: string)`), is told the fault's file,
  line and reason, with the values the run worked out (`generic/faults.rs`). The toy
  names `console.fault` and shows `! fault in <body>: scripts/t.pta:16: …` on wasmi,
  wasmtime and the interpreter. A split of more than a value holds names both numbers.
  `split_too_much.pta`.
- **D24, D25, D26, D34 and the doc half of D28:** items.md (an uncalled generic function
  builds), expressions.md (`random` works on a host that names its draw), statements.md
  (a bare value ending a body is P0319), unique.md (`Coins.zero` is a var's starting
  value; `split(0)` gives an empty one), types.md and lexical.md (a mod's type may take a
  handle type's name).
- **D27:** `x.Type` of a mod not depended on is P0608.
- **D28 (code):** a mod's type may take a handle type's name; `toy.Spot` names the
  host's. `host_type_name.pta`.
- **D31:** `x++` says there is no `++` (one error); text that never closes is the one
  error, at its quote; `internal fn` in a trait is P0429 at the word; an assignment in a
  closure is said at its `=`; a unique value handed over in a closure is P0725 alone;
  `random(from:)` takes a unit's var by its name (P0955 said "by its name" to a var).
  Mistakes `plus_plus`, `closure_assigns`, `trait_fn_internal`, `text_unclosed_in_call`,
  `unique_in_closure`; `random.pta`.
- **D32:** P0511, P0819, P0902 and P0903 say the rule, not "in this compiler yet".
- **D33:** the toy's `patina check` and `run` show each label, help and fix under the
  diagnostic's line.
- **D36:** not a disagreement; nothing to do.

**Calls made overnight.**

1. **D9: floats and quantities go in text, bools don't** (the brief's call). A float is
   written by the core's own `float_text`, the same on every host and runner, so text
   holding one is deterministic. The same holds for a `string`: Manifold refused a
   quantity in one (P0328, "made a number first"), and now writes it in its unit; its
   tests `spin` and `text_per_reader` say so.
2. **D10: `print` takes a string on every host** (the brief's call); hosts.md, the toy
   README and P0221 agree.
3. **D5/D6: optional fields and list fields in structs are allowed** wherever the struct
   is kept, as decisions.md's Structs entry reads; P0433 is kept only for a trait's
   struct or a `ref`, which data fills.
4. **D7/D8: a swap carries defaults and renames** on every decoder, as decisions.md's
   saves entry promises.
5. **D28: a handle type's name can be taken by a mod's type**; the host's stays reachable
   as `toy.Spot`. A host's words are known by shape, as D19 below. Manifold's
   `enum Entity` now builds (its test `s11` expected P0404).
6. **D11/D30: a top-level function is a function like a unit's**: it stands for a
   closure and may take `..T`. The docs said so; the code was behind.
7. **D13: the docs were wrong.** A first pass checked every mint for fixed text; that
   refused Manifold's coin mods (`Coins.mint(amount, reason: from)`), and decisions.md's
   B7 correction of 2026-11-20 had already settled that an amount's reason is any
   string. The check was taken back and the docs made to agree. **D14: an amount can't
   be destroyed (P0727)**, as unique.md says; the code gave P0206.
8. **D27/D15/D29:** an unknown mod's `x.Type` is P0608 (the mod is what is missing);
   a foreign interface naming a private type is P0417, as a local one is.
9. **D16: a map of unique or conserved values has `int` keys**, decided under the
   owner's delegation: each entry is a cell named by its key, and a number names it the
   same in every save and on every host. The code already refused other keys; the rule
   was undocumented.
10. **D20: the core folds an interval, the host rounds it.** A host runs a timer that
    doesn't wait on its own schedule, so it is told the interval's length, not only its
    text: a whole count of ticks nearest it, at least one. `t` is the toy's unit of
    ticks, as host-words.md already said.
11. **D21: P0811 where the wait is written**, not what the operator later makes of it.
12. **D22: level words are a prefix on a one-string print**; a run that faults is marked
    `undone: ` line by line; a handled failure's prints stand as written (decisions.md
    Debugging), since they are the code's own path.
13. **D23/D35: a fault's line is one preformatted string through a new optional guest
    member (`guest.fault`)**, made in the module (a data segment per site, joined with a
    worked-out reason by `patina.fault_text`), so a host needs no line table. A host
    without it hears the trap alone, as before.
14. **D19: the shape rule stands** (checked against git history and decisions.md, the
    2026-12-06 entry "host words are known by their shape"): a host reserves only the
    words its profile's `reserved` list names; `tick`, `sole` and `stock` are names on the
    toy. decisions.md, lexical.md and host-words.md say so; `host_words_as_names.pta`.
15. **D4: `self` passes where a trait the unit offers is wanted** (the owner's 2026-12-05
    decision, OwnThing): the front end now agrees with the build.
16. **D17: the build is right**, and the front end is made to run the build's passes
    rather than a copy of them; the bodies both make are in one place
    (`patina_sema::made`).
17. **D18: a message's noun is the profile's or neutral**; Manifold's text changes where
    its words differ from the old literals (see the oracle below). Messages reachable
    only through Manifold-only features (screens, client code, replicate scopes) still
    name its nouns; the new test covers what the toy and the net host reach.
18. **D31: `++` and closure assignments are parser errors (P0101) with their own words;
    `internal` in a trait is P0429 from the parser**, the code the catalogue gives that
    mistake.
19. **D31: `random(from:)` takes a var by name** as it takes a local or a setting: the
    list is read twice (its count and its draw), which a var's read allows.

**Left, with a plan.**

- **D1: a failed function's started task still runs.** The undo of a started task lives
  in the generic waits code (`generic/paused/`), which this pass stayed out of. Plan: on
  `RunEnd(0)` (the call undone), cancel the tasks started since the matching `RunBegin`,
  as the vars and events are put back; the interpreter's world already keeps the list.
- **D4 at run time:** `self` passed as a trait builds and is checked alike, but the call
  through it (`patina.trait.Named.name` on the unit) faults on every runner. The call is
  made in `generic/calls/`, which this pass stayed out of. Plan: lower a unit's `self`
  as a trait value to the unit's own call (its key and handle), the way a `needs`
  value's trait call is.
- **D35's last part:** a fault of the task runtime's own (calls that wait nested too
  deep) traps through `patina.host.fail_here` in `generic/paused/`, so it names no call.
  Plan: have `fail_here` call `guest.fault` with the reason it already holds, as
  `faults.rs` does for a foreseen fault; the interpreter tier keeps quiet to match until
  then.
- **D18 beyond the toy's reach:** the messages listed in call 17.

**Commits.** Core (`exp/agnostic-audit-fixes`, on `41af42c2`): 5200b09b, 453c0d66,
1a32174c, d81afed1, 3ff00507, c5406e65, baedb305, c6aed84f, 01452033, e73fc3a1,
b3aa3fbd, 2ee8967b, 9240e8a9, ca4b344b, 58c7f0e1, then this log. Manifold
(`exp/agnostic-audit-fixes`, from `d6f9743`): a78e53e (its tests read the new messages
and rules; the errors README regenerated). The pin is not bumped. Nothing is pushed.

**Verified.**

- The audit's probes (`h.sh`'s harness, on wasmi, wasmtime and the interpreter): 127
  programs, 158 mistakes and 29 mod sets. Every changed output is a finding fixed or a
  decided rule; none differs between the build and the interpreter's front end. What
  still differs from the report's expectation is listed under "Left" (D1, D4's call,
  D35's last part); the probe of D2 and D3 is stage 20's.
- Core: patina-toy's tests while iterating (41 passed after the last change); at the
  end `cargo test --workspace`: 574 passed, 0 failed, across 114 test results (573 at
  stage 22). `decision-proofs.md`: 147 proved, 4 no code, 1 untested.
- Clippy `-D warnings --all-targets` on patina-sema, patina-syntax, patina-interp,
  patina-db, patina-link, patina-toy, patina-host and patina-backend, `cargo fmt`,
  `split_tests.py --check` and `git diff --check`: clean. The one new file,
  `patina-sema/src/made.rs`, is under 1,000 lines.
- Manifold, with the core linked: `patina-manifold` and `patina-manifold-db-tests`,
  1,753 passed, 0 failed, against engine `engine-interop` (10 failed before its tests
  were updated: each a message's words or a rule decided above).
- **The oracle**, once at the end. Manifold's CLI (`-p patina`, release) built on the
  linked core, against `baseline-7f714520.json`: no difference in 261 cases. The engine
  input is `engine-interop` at `10a5124188`, so the record names a different engine and
  nothing else. No case's output changed (no oracle case raises a message this pass
  reworded, prints a level, faults, or puts a quantity in a string), so no new baseline.
  Manifold was unlinked and its `Cargo.lock` put back.


### Stage 22b: calls and waits across carriers, and the net host's runner (2026-12-08)

Stage 22's deferred Goal 2, on the net host: the link's half and the runner's half of
the plan in stage 22's log, built on `41af42c2` and rebased onto `0c0a8663` (the audit
fixes; no conflicts), then three of the audit's leftovers (below).

**The link's half** (`crates/patina-link/src/generic`):

- **A call onto another carrier goes through the host** where the host keeps instances
  and names `mods.call` (`calls/carriers.rs`, new). `CallAbi::own_calls` finds the
  mod's own functions its code calls onto another carrier (`patina.remote.<q>`, the
  bulk reads, and the mod's own trait offers of a trait it calls through); each gets a
  `patina.remote.<q>` entry that calls `q` directly when the target is the run's own
  handle, and otherwise calls the host (`CALL`) with the mod's own unit and function
  ids and the target's handle. The call table's new `own` lines tell the router to
  route those back to the same mod, and `serve` dispatches them as it dispatches
  another mod's calls. `remote.rs` then makes only `has`, the bulk reads and the frame
  no-ops (`Reach::through_host`): no in-module entry, so neither `start` nor `emit`
  reaches `refuse_what_cant_run_inside` (the P0990 at link, lifted).
- **The router keeps running-ness by mod and handle** (`Router::by_handle`,
  `enter(m, handle)`, `depth()`), and refuses a call back into a run in progress on
  the same handle or one further out; a router of singletons keys by mod alone.
- **A waiting call onto another carrier** is lowered as `patina.remote.<F~begin>`,
  whose entry answers `answer_key(unit, task, handle)` either way, and
  `patina.remote_answer.<F>` reads the result (`own_answer_entry`), as between mods.
- **A wait on another carrier's event** (`paused/waits.rs`): `ON_EVENT` and
  `TAKE_EVENT` on an entity other than the run's own listen on
  `carrier_event_key(handle, event)` (`patina_ir`, the top bit set); the link knows
  statically which unit events some code waits for on another carrier
  (`Events::carrier_waits`), and `hear_all` sends each of those, when raised, on the
  raising handle's key with its bytes (`SIGNAL`).
- **The run's place**: `RUN_HANDLE` and `RUN_CTX` (`patina_ir`) read two globals set
  where a kept run begins (`RunPlace` in `link.rs`).
- **Limits** (`generic::limits`): `CarrierCallWaits` is lacked unless the host declares
  instances, `mods.call` and `tasks.signals`; `CarrierEventWaits` unless instances and
  `tasks.signals`; the new `CarrierCallEffects` unless instances and `mods.call`.
- **The checker** (`patina-sema`): `Lack::CarrierCallEffects` and
  `purity::check_carrier_calls`, run by the database, refuse a call onto another
  carrier whose code (or what it calls) starts a task or emits, on a host that runs it
  inside the caller's run (P0984, naming what starts or emits and where). Purity's acts
  gained `Act::Emit`.

**The runner's half:**

- `crates/patina-net/src/run`: a `Plan` (`// run: node 1 Ringer, node 2 Bell Lamp,
  beats 8, reload 3, call 1 Ringer.report`), a `Schedule` (`on start`, `on beat`),
  the `NodeTier` trait and `drive`, which reuses the toy's `Transcript` and `Stop`;
  `build` (the database over `NetHost`, the build and the kept analysis).
- The interpreter tier (`run/interp.rs`) is the toy's `InterpMods` on carriers: one
  world for each node (`InterpMods::on_carriers`), the net's members as a `Profile`, a
  find hook from the plan's nodes. The toy's interpreter gained the `Profile`/`Member`
  table, per-world carriers (`Stub::carrier`, `Interp::carried`), and answers
  `RUN_HANDLE`, `RUN_CTX` and another carrier's event waits.
- The wasmi tier (`run/wasm.rs`, `run/wasm/imports.rs`): a pool of `POOL` (8)
  instances, one for each depth of calls in progress; the host keeps each (part, node)
  copy's bytes, each node's wake and listened keys, the outbox, and for each open
  transaction what it may change.
- The wasmtime tier (`tests/support/component.rs`), the same over the component.
- `conformance/net/` (five programs, one transcript on all three tiers):
  `carrier_wait` (a waiting call onto another node, two in flight, a reload between),
  `carrier_event` (a wait on another node's event, alone and as an arm of `wait first`,
  the same event of a third node's copy not waking it, a reload), `carrier_effects`
  (start and emit inside a call onto another node, and onto the run's own node),
  `carrier_fails` (a failed call onto another node undone alone; a caller that fails
  after one undoes it too), `carrier_reenter` (a chain of calls through three nodes
  that comes back to the first traps; a call on the run's own node runs inside it).
- The net host: `find.all` (`world.all(Part)`), and its `group` role names a `Crew`
  host type of its own.

**Docs:** P0980's and P0981's entries say what a host of instances carries, their net
examples now build, and each has a "No toy example" line; P0984's entry gained the
carrier-effects case; P0990's needed no change (the checker refuses first, the link's
refusal stays a second line). `hosts.md` (a host of instances that routes calls, a
wait on another carrier's event, the can't-do list), the net README (no "waits across
nodes", the runner), the status page (stage 22b, the deferred list, 17 codes with no
example). Two decisions gained net proofs; `decision-proofs.md` regenerated
(unchanged: its counts are by entry).

**The audit's leftovers** (`E:/manifold-worktrees/patina-audit-2026-12-08/REPORT.md`):

- **D1, a failed function's started task still ran.** A task started inside a call that
  can fail now joins that call's transaction. `generic/marks.rs` (new) is a stack of
  marks over a growing list's length, one per open nested run; the event queue uses it
  as before, and the task table (`paused`) now keeps one too: a failed nested run cuts
  the table back and takes back each dropped task's unit count of starts.
  `host_inst` hands `RunBegin`/`RunEnd` to both. The interpreter's `Stub` drops the
  tasks a failed nested run spawned. Probe: `conformance/core/fail_drops_task` (a task
  started before the failing call and one after it run; the one inside doesn't).
- **D4, `self` passed where a trait is wanted faulted.** The checker gives such a thing
  the offer `fnv1a(<unit key>)`; the call ABI listed and served the unit by
  `fnv1a("<mod>::<Unit>")`. The ABI's offer is now `calls::offer_id`, the key's hash, for
  the table's `offer` lines, `own_offers` (so `trait_entry`'s compare), `trait_guard`
  and the trait functions' serving lines; calls by name keep `unit_id`. A lone script's
  interpreter tier now makes the call ABI's trait entries too (it had no stub). Probe:
  `conformance/core/self_as_trait`.
- **D35, a runtime fault named nothing.** `patina.host.fail_here` is made by
  `generic/faults.rs` whenever the code calls it, and says its reason through
  `guest.fault` before the trap; the interpreter tier says a line-0 fault's reason.
  `deep_waits.out` now ends `: calls that wait are nested too deep (at most 32)`.
- Also: `Router::route` indexed an unregistered running mod (a panic on the toy CLI's
  lone mod); `generic_remote`'s carrier-effects test reads the checker's P0984.
- Docs: `hosts.md` (the offer id; a runtime fault says its reason), `decisions.md`
  (the two probes as proofs).

**Calls made overnight:**

1. **The router's key.** By (mod, handle) only on a router of instances
   (`Router::by_handle`); a router of singletons normalizes the handle to 0, so the
   toy's mods keep their mod-level re-entry rule unchanged.
2. **`own` lines, not `serve-own`.** The table writes the mod's own carrier-called
   functions as `own` lines; the router routes one only while its mod is the innermost
   running, so no other mod can reach a function the mod didn't make `pub` to it.
3. **A call on the run's own handle is direct.** The entry compares the target with
   `RUN_HANDLE()` and calls the function on the run's frames: through the host it would
   be a call back into a running (mod, handle), which the router refuses.
4. **`RunPlace` globals** for the run's handle and frames, set where every kept run
   begins, instead of passing them down: the remote entry is called from any depth of
   the run's code.
5. **The carrier-event set is static.** Only unit events that some `ON_EVENT` on an
   entity other than the run's own waits for (a constant key) are sent; the
   interpreter sends every waited event, which the hosts drop unheard, so no transcript
   differs.
6. **`GONE_ON` is a no-op on generic hosts.** They have no notice of a carrier going
   away; a wait on a gone carrier's event waits on (deferred, below).
7. **`Crew` is a `placed` host type**, as Manifold's `Team`; nothing else needed it.
8. **`find.all` on the net host**, which every program needs to name another node.
9. **Start and emit refused at P0984**, beside the other carrier reaches, with the
   link's refusal kept for a host of instances with no `mods.call`; no new code.
10. **The runners share the toy's**: the net crate depends on `patina-toy` (its outbox,
    transcript, `Stop` and `InterpMods`), the toy's interpreter generalized by a
    `Profile` and `on_carriers` rather than copied. The toy dev-depends on `patina-net`
    for the reference test, a dev cycle Cargo allows; a shared runner crate can follow
    if a third host needs one.
11. **The lacks also require instances**, so a host of singletons stays refused at
    P0984 first, consistently.
12. **The built tiers keep a whole snapshot per transaction** (copies, wakes, listened
    keys, outbox length), not the toy's per-mod `Entered`: the copies are the host's,
    so a snapshot is all of it, and a test host needs nothing cheaper.
13. **A fixed pool of 8 instances**; deeper nesting traps with its reason.
14. **P0980 and P0981 show no refusal on a test host** ("No toy example."), instead of
    a fixture host lacking only `tasks.signals`: a third host for one member is weight
    with no other use. Codes with no example: 15 → 17.
15. **The plan's words**: `node <handle> <Part>…` instead of `nodes N` and `add`, `beats`
    for the net's beat, and no `fire` (the net fires no host events the programs need).
16. **A never-guard follows the call's arity**: a callee in `framed_guards` is called
    with the frame table first, so its guard is `remote_guard_never_framed_fn` (new;
    `remote_guard_never_fn`, which Manifold calls, is unchanged). Found by
    `carrier_reenter`.
17. **The interpreter's reload is a no-op** (its worlds hold values); the built tiers
    make fresh instances, the host keeping everything else.

18. **One marks stack for both lists** (`generic::marks`), rather than a second copy
    in `paused`: the event queue's code moved there unchanged.
19. **A dropped task's start count is taken back**, so the next `start` gets the id it
    would have had: undone means no trace, ids included. The interpreter's ids are its
    own sequence and aren't taken back (no transcript shows them).
20. **The offer is the unit key's hash**, the checker's value (and Manifold's type id),
    not the ABI's `<mod>::<Unit>` hash: one value per thing on every host. A unit the
    front gave no key (none does today) falls back to its `unit_id`, which no thing of
    it can carry anyway.
21. **The lone-script interpreter tier uses the call ABI's trait entries** rather than
    a stub of its own, so the code it runs is what the built tiers run.
22. **A runtime fault says its reason with no place.** The check runs in the task
    runtime, which has no site of the call; naming it would need a site-to-line table
    at run time, not built.

**Deferred:**

- A wait on the event of a carrier that goes away: generic hosts have no notice of it
  (`GONE_ON`), so the wait doesn't end with `none` there.
- Several mods on carriers in the net runner (it runs one mod; `mods.raise` is
  dropped), and timers (`on every`) there.
- Bevy declares instances without `tasks.signals` or `mods`, so its limits are as
  before; it gains these when it declares them.

**Commits** (on `exp/agnostic-core`, not pushed): `97a24b7f` ir, sema: names for a run's
place and another carrier's events, and the carrier-effects check; `04053896` link:
calls onto another carrier through the host, and waits on another carrier's events;
`48358a81` net: the runner on many nodes, on three tiers, and conformance/net;
`afd47740` docs: the status page's deferred list, and the decisions the net programs
prove; `e3630f16` link: an own-line route asks only a registered mod; the
carrier-effects test reads P0984; `d9206867` generic: audit D1, D4, D35; `6c2c749c`
interp: the failed run's start marks are named in the core's own words; and this log.

**Verification:**

- `cargo test --workspace --no-fail-fast`: 115 test binaries, 575 passed, 0 failed, 0
  ignored. (A first run stopped at `game_words`: the interpreter's new field said
  `spawn`, one of Manifold's words; renamed.)
- The toy's conformance (every core and mods program, three tiers), the net's
  conformance (five programs, three tiers), `decisions`, `reference`: pass.
- clippy `-D warnings` on patina-ir, -sema, -db, -interp, -link, -toy and -net
  (`--tests`); `cargo fmt --all`; `split_tests --check`; `git diff --check`: clean.
- The oracle, Manifold's release CLI (d6f9743) built on this core through
  `tools/link-core.sh` (unlinked after, `Cargo.lock` restored): no difference in 261
  cases against `baseline-7f714520.json` (its engine input is `engine-interop`
  10a5124188, so the records compare on outputs only), and none against the capture
  made before the rebase and the audit's leftovers.

### Fuzzing extension (2026-12-08)

Item 4 of the verification plan, widened (`crates/patina-fuzz`, `docs/fuzzing.md`), on
`exp/agnostic-fuzz`, built on `0c0a8663` and rebased onto `249a8dc3` (stage 22b; no
conflicts).

**What the campaigns cover now:**

- **A fifth differential path** (`tests/differential.rs`): the component the toy's
  generic backend builds from the generated program, run on wasmtime as the toy runs
  it. Its answers are read back from the state it keeps (`src/state.rs` reads a var's
  bytes out of `save-state`), so a float is compared to the bit; a fault's words are
  compared with the other compiled paths' after its place.
- **Several mods** (`tests/several_mods.rs`, `src/multi.rs`): projects of two to four
  mods with calls into dependencies (failing, handled, undone across mods), a trait
  declared by the first mod and offered by others' actors (`world.all(Tr)`), `if mod`
  on optional dependencies loaded or not, events heard by their own actor and by other
  mods, private events nothing hears, and ticks. The toy's interpreter, wasmi and
  wasmtime give one transcript with every mod's state, equal to a model in Rust
  (`src/multi/model.rs`).
- **The ledger** (`tests/ledger.rs`, `src/ledger.rs`): mints, merges, splits, burns,
  hand-overs to and from other mods, a dependency's call that mints and may fail, a
  mod's own moves that fail half way, a split past what a held value holds (a fault),
  a run that ends holding coins (refused). After every run on all three runners no
  cell is negative and the cells' total is what was minted less what was burned; a
  faulted run changes no cell.
- **Many nodes** (`tests/net_nodes.rs`, `src/net.rs`, after the core moved to 22b):
  parts on two to four net nodes calling across nodes, waiting calls onto another
  node, waits on another node's event, `on beat` events, reloads between beats; the
  net's three runners give one transcript.
- **Never crash, wider** (`tests/never_crash.rs`): whole builds and language-server
  sessions on the net host's bundle (its prelude and the catalogue's `host=net`
  examples); interface text (the toy's programs of several mods and the format's
  examples, header and body mutated) through `check_interface` on both hosts and a
  dependent's reader and build; `host.json` with `surface`/`guest` nodes changed
  (about one in five loads; those build a script of the host's corpus).
- **`patina-wire`** (`tests/wire.rs`): its reader's primitives and the decoders of the
  encoding's Rust rows and of the derive shapes its tests define, on any bytes: no
  panic, no hang, and what reads writes back the same; values read back bit for bit.

**Bugs found and fixed:**

1. **An event nothing hears trapped the compiled code** when another event of the mod
   is heard (a handler, a wait, another mod): `Events::hear_all`'s loop matched only
   heard events' records, so an unheard one's fell through to the "queue written past"
   trap; the interpreter passed it over. Now every event's record is known and an
   unheard one is skipped (`generic/events.rs`). Found by the many-node campaign; it
   reproduces on the toy with one actor that hears `a` and raises `b` and `a`. Probes:
   `conformance/core/unheard_event`, `conformance/net/unheard_event`.
2. **The formatter glued an asset and a member's dot** (`@test:horde_walker .name` to
   `@test:horde_walker.name`, refused by its meaning check), found by the real-mod
   port and passed on by the integrator. R6 keeps the space (`format/print.rs`); the
   reproducer is a formatter rule test, and it and the minimised case are corpus seeds
   (`corpus::SEEDS`) and a fuzz regression test. No other literal glues: a number ends
   at a `.` with no digit after it, and a clock needs `:` and digits touching, which
   the formatter never writes.
3. **A host profile's `inline` direction of the least `i64` panicked** the bundle's
   reader: `x.abs() <= 1` overflows on `-9223372036854775808`. Now `(-1..=1).contains`
   (`patina-host/src/lowering.rs`), and the lowering test refuses that profile. Found by
   the long run's profile campaign (seed 1, case 315).

**Findings left as they are** (`docs/fuzzing.md`, "Findings"):

1. **A list of zero-size items reads its whole length**: `from_bytes::<Vec<()>>` of
   `ff ff ff ff ff ff ff ff ff 01` loops 2^64 − 1 times. The specification lets an item
   take no bytes, so the length can't be bounded by what is left; no Patina type has
   such a list. Left for the owner (a cap, or a rule that a list's item takes a byte).
2. **`Coins.zero` outside a var's start says P0203** ("there is nothing called `Coins`
   here") where `docs/reference/unique.md` names P0701: `return Coins.zero`, or `let c =
   Coins.zero`, in a mod that declares `pub stock Coins`. A diagnostic's wording and
   code, not a wrong build.

**Calls made overnight:**

1. **The runners are shared, not copied.** The toy's and the net's component runners
   are their tests' support files, included by `#[path]` (`component`,
   `net_component`); the toy's gained a `save_state` accessor.
2. **The fifth path reads kept state**, not printed lines: print rounds a float to six
   places. The fault's place (`file.pta:line:`) is dropped before the compare.
3. **`patina-wire-derive` is a direct dependency** of the fuzz crate rather than
   `patina-wire`'s `derive` feature, which rebuilt half the workspace.
4. **The several-mods generator keeps to what the toy runs**: only handlers ask
   `world.all(Tr)`; a trait's `poke` calls nothing and reads no dependency; hearers
   raise nothing and call nothing that may; unloaded mods are only optional
   dependencies. A call back into a running mod traps by design, so it isn't
   generated, and an own event's handler asks no `world.all(Tr)`: the long run (seed 1,
   case 340) found that such a handler, run at the end of a function another mod
   called, pokes the caller while its run is in progress (a trap on every runner, which
   the model doesn't model). After a fault the check reads no mod's state: a
   component a trap went through can't be entered again, and a plan ends at a fault.
5. **The model's event order** is the backend's: a run's own handlers at its end, then
   what it told, first in first out, to the other loaded mods in load order, each a run
   of its own; a failed call puts back every mod's state and cuts the told list.
6. **Conservation is counted by vars** (`minted`, `burned`) undone with the ledger,
   so the law is checked after every run and on faults, not just at the end.
7. **`grab` returns `Coins.mint(0, …)`** on its empty branch, not `Coins.zero` (finding
   2 above).
8. **The many-node campaign compares runners only**, with no model: the transcript of
   cross-node waits and reloads is the net runner's own, and three runners that share
   no lowering are the check. A function of part `k` calls only later parts, so chains
   end; a call back into a running node is still generated now and then (a fault, the
   same everywhere).
9. **A hang shrinks six tries**, not four hundred: each try costs its deadline. The
   wire campaign found the zero-size list hang that way, and leaves `Vec<()>` and
   `Vec<Empty>` out of its laws with a comment.
10. **Seeds join the corpus** (`corpus::SEEDS`) for shapes the real files lack.

**Commits** (on `exp/agnostic-fuzz`, not pushed): `5c084f28` patina-fuzz: the component
on wasmtime, several mods, the ledger, interfaces, profiles and patina-wire; `496969ae`
generic: an event nothing hears is passed over in the queue; `18ba10d0` patina-fuzz:
programs on the net host's many nodes, unheard events in several mods; `bb162526` fmt:
a member's dot after an asset keeps its space; `9656907e` host: an inline direction
of the least i64 is refused, not a panic; `0e22ee4f` patina-fuzz: an own event's
handler pokes no one, no state read after a fault, bigger net and profile runs; and
this log.

**Verification:**

- The default run (`cargo test -p patina-fuzz`, seed `0x5eed0f7a71a`): 29 tests pass;
  the longest are the net's 120 programs (58 s), the differential's 250 (44 s), the
  several mods' 100 (43 s), the ledger's 80 (31 s) and never-crash (32 s, its nine
  campaigns in parallel).
- The long run (`PATINA_FUZZ_SEED=1`, 924 s in all): the differential's 1200 programs,
  the several mods' 400, the ledger's 400, the net's 400, the wire's 150 000 and
  never-crash at 3000 cases each. Two failures: the profile panic (fixed, bug 3) and
  the several-mods poke of a running caller (the generator's, call 4). Both campaigns
  rerun clean on the same seed (400 programs; 3000 profiles).
- The toy's and the net's conformance (with `unheard_event`), the formatter's rules,
  the host's lowering test, the fuzz regressions: pass.
- `cargo test --workspace --no-fail-fast`: 119 test binaries, 590 passed, 0 failed, 0
  ignored.
- clippy `-D warnings` on patina-fuzz, -toy, -host, -link and -syntax
  (`--all-targets`); `cargo fmt --all`; `split_tests --check`; `git diff --check`:
  clean.

### Stage 24: the generic host's leftovers (2026-12-08)

The leftovers the status page listed for a data-only host, on `249a8dc3`, rebased onto
`7dcfa00e` (the fuzzing extension; no conflicts). Seven goals: five built, two left
with a written plan (the status page's deferred list).

**Built:**

1. **Runtime fault lines** (`aaf81d21`). Every fault the module says through
   `guest.fault` names its file and line, on the interpreter, wasmi and wasmtime. The
   member's shape is now `func(site: option<u32>, why: string)`: a site of the
   module's site table, which is the `patina.debug` section the backend already
   writes (kind 5, a site's file, line and column), read by a host with
   `patina_link::generic::sites::SiteTable` (`place(site)`, `say(site, why)`). A
   foreseen fault passes its own site; a fault of the runtime's own (`FAIL_HERE`: waits
   nested too deep, a refusal, a pause that waits for too much) passes the *site
   register*, a global a statement sets from a constant just before it calls code that
   can fail the run (a fixed point over the call graph, `faults::can_fail`) and each
   export clears; a check at a run's end (`FAIL_RUN`: the run still holds a conserved
   value) passes none, and the host names the run. The interpreter keeps the same rule
   (`Machine::file`, restored per frame; `placed`). `deep_waits.out` gained its line,
   `stock_lost.out` its reason; both hosts' WIT take the new shape (the net host gained
   `log.fault`). How a Rust mod's trap plugs in is on the status page (Interop).
2. **A host call's refusal** (`eeb43d09`). A member that says `"refuses": true` is
   answered with `result<T, string>`; the glue reads an `err` and fails the run at the
   call's line with ``"`Store.spend` was refused: " + the host's reason``
   (`FAIL_JOINED`, made by the backend). The toy's `Store.spend` refuses to spend more
   than a key keeps (`conformance/core/refused.pta`, three tiers); the interpreter's
   `Stub::refusals` hook does the same. The last untested decision is proved:
   `decision-proofs.md` says 152 entries, 148 proved, 4 with no code, 0 untested.
3. **A ledger's cells move on a swap** (`a5f219cc`). `carry::cell_moves(old, new)`
   compares two builds' vars that keep conserved amounts (`VarShape::keeps`): a var
   renamed with `was` moves its cell and every cell under it (`Bank.jars/7`); one
   dropped, its unit dropped, or changed so it starts again is a reason to refuse the
   swap (P0975, as `decisions.md` says amounts leave only by `burn`). The toy's runner
   hands the moves to each tier's ledger (`Tier::swap(moves)`, `Ledger::rename`), or
   declines the version (`Tier::decline`) and runs the old code on
   (`swap_stock_renamed.pta`, `swap_stock_dropped.pta`).
4. **A wait on a carrier that goes away** (`ef7e4c04`). `guest.instances.gone: true`
   says the host sends a carrier's gone notice when it drops one: an answer with no
   values on `patina_ir::carrier_gone_key(handle)`. `GONE_ON` makes the pause listen
   for it too, and `again(id)` gives `GONE` when the resume came of it, so the wait
   ends with `none`. The net host declares it; its plan takes `gone 3 after 2`
   (`NodeTier::gone`), proved on three tiers (`conformance/net/carrier_gone.pta`).
5. **What offers a trait, by distance** (`7de6de38`). `guest.mods.near`,
   `func(find, x, y, z, within) -> list<tuple<u64, u64>>`, the place the prelude's
   `place` role; the call ABI's trait query asks it when the code gives a region, and
   `Lack::TraitsNear` is lacked only without it. The toy names it
   (`conformance/mods/find_trait_near.pta`); P0989's catalogue example moved to the
   net host, which lists no offers.
6. **Several mods on the toy's command line** (`bff06d02`). A project whose one script
   is written as several mods (the conformance/mods format) is checked, built (a
   component per mod) and run together (`mods::run_together`, `mods::router`); a CLI
   test runs `find_trait.pta` as a project.

**Left, each with its plan on the status page:** `upgrade` on a host of instances
(P0986; the largest item: a version record in the copy's bytes, the upgrade reading the
old copy's record, a swap that doesn't run it, and a release step on the net runner),
and several mods and timers on the net runner.

**Calls made overnight:**

1. **The site table is the debug section, the site a register.** wasmi gives no
   backtrace, so the module must say where it is. A number per fault, read in a table
   beside the code, keeps lines out of every call; a register set only before calls
   into code that can fail the run costs nothing elsewhere.
2. **`fault` takes `option<u32>`.** A check at a run's end belongs to no statement;
   `none` says so rather than a made-up site.
3. **The register isn't cleared in `cabi_realloc`.** The host calls it inside an
   import (to hand back a string), and clearing it there lost the refusal's site.
4. **Traps the host raises are the host's to describe** (re-entry), and traps only a
   host breaking its contract reaches (an answer misread, an unknown entry) stay bare.
5. **`refuses` is a member's own field**, beside its function, not a lowering flag; a
   member can't both refuse and fail with a script's error type.
6. **A refused swap runs the old code on**, rather than ending the run: what a host
   does with a save it can't take live. The compiler's P0975 says it at the var first;
   the host's check is the backstop, by name and type alone.
7. **The gone notice is an answer on a derived key**, not a new export: hosts of
   instances already route answers to the handles listening, so the notice reuses
   `deliver`, and `guest.instances.gone` only says the host sends it. A resume that
   came of the notice finds the carrier gone; the read doesn't take it, so every
   handle of that carrier the resume finds again is gone.
8. **`guest.mods.near` is its own member**, not a region on `things`, so a host that
   lists offers needn't know places.
9. **A project of several mods is one script in the conformance/mods format**, as the
   brief named, rather than a folder of mod folders with manifests (Bevy's case).
10. **Left `upgrade` on instances and the net runner's mods** as the largest items, with
    plans, per the brief.

**Verified:**

- `cargo test --workspace --no-fail-fast` once, after the rebase (patina-fuzz in it):
  119 test binaries, 592 passed, 0 failed, 1 ignored. While iterating: the toy's,
  the net host's and the mods' conformance, and the touched crates' tests.
- clippy `-D warnings` (`--all-targets`) on patina-link, -interp, -toy, -net, -host,
  -ir, -wasm and -fuzz; `cargo fmt --all`; `split_tests --check`; `git diff --check`:
  clean.
- The oracle, once at the end: Manifold's release CLI (`40dcb55`) built on this core
  through `tools/link-core.sh` (unlinked after, `Cargo.lock` put back), against
  `baseline-7f714520.json`: no difference in 261 cases (the engine input is
  `engine-interop` `10a5124188`, so the records compare on outputs only). No output
  changed, so no new baseline. Manifold constructs none of the changed types and
  implements neither runner trait, so its own tests didn't run.

### Stage 25: brains leave the core, the last role tables, and the editor's marks (2026-12-08)

Worktree `E:/manifold-worktrees/patina-s25`, branch `exp/agnostic-s25` from `249a8dc3`,
rebased onto the fuzzing extension (`7dcfa00e`) and then stage 24 (`5620266d`);
Manifold in `E:/manifold-worktrees/patina-manifold-laneb`, branch `exp/agnostic-s25` from
`40dcb55`.

**1. Manifold's brains leave the core.** `patina_sema::brains` is gone: the brain file's
types (`BrainDef`, `TreeDef`, `MemoryKindDef`, `MemoryType`, slots, targets, the merged
brain and the archetype patches), the assets' `brains`, `trees` and `memory_kinds`, a
unit's `brains`, `hooks` and `brain_events`, the memory typing of `recall`, `remember` and
`forget`, and P0487 to P0489 all moved to `patina-manifold` (`src/brains.rs`,
`src/dialect/memories.rs`, `dialect/codes.in`, `docs/reference/errors/p04.md`, with an
example each). What the core gained instead is generic:

- A host's data files' contents live in `Assets::data` (Manifold's `Brains`), merged with
  a dependency's; a unit's host facts in its `ext` (`KindData`; Manifold's `BrainUse`,
  hashed into the unit's shape). Manifold reaches both through extension traits
  (`BrainAssets for Assets`, `BrainUnit for UnitSig`), as it already did for blocks.
- `KindData::names_fn(func)` (and `UnitExt::names_fn`): the host's data names this
  function, so a build never leaves it out (`instances::may_be_left_out`), which was
  `brain hooks` by name.
- `Dialect::data_refs(&Assets) -> Vec<DataRef>`: the places a host's data files name
  the mod's code, which the language server's rename follows (was its own brain-slot
  walk). The rename's message says "data files".
- `HostDescription::exports`: a host's own `host.json` tables the core doesn't read,
  whole, by name (Manifold's `brain_hooks` lives there now; `BrainHooks` and
  `code_names` moved to Manifold).
- `LinkInput::assets` replaces `memory_types`: the backend reads what it needs of the
  assets itself.
- The memory members are typed in Manifold's `call_member`, the hook that already types a
  host member by what its arguments name.

The game-word guard counted the brain words first (`00e75612`: `creature`, `brain`,
`sense`, `memories`, `recall`, `remember`, `forget`; 122 uses, `forget` in the IR
optimiser kept as the core's own sense), then the move took it back to 3.

**2. Asset kinds as roles.** The profile's new `asset_roles` table names which asset
kind plays `narrowed_carries` (the units a narrowed handle carries: Manifold's
`player_component`), read by `Assets::narrowed_carry(kind, unit)`. The core names no asset
kind now; `memory` went with the brains.

**3. The reload shape's kinds.** The engine doesn't read the reload shape section
(`PATINA_SAVE_SHAPE`; no reader in `engine-interop`), so no format change was needed:
the profile's new `saved_kinds` table names the words for `handle` and `asset` (Manifold:
`EntityRef`, `AssetRef`), and `reload::conversion` takes them (`HostKinds`). A host
that names none converts no kept handle or asset. Also fixed: `words::merge` merged
`event_roles` but never kept the result.

**4. The editor's items** (Manifold's not-built list):

- *Spent values* (entry 1047): the unique-value pass also says where each value is
  spent (`unique::spent`: the place written where it is handed over, and any written
  after). *A host's marks* (entry 415): a new hook, `Dialect::value_marks(&MarksIn)`;
  Manifold's marks a request's values from a player's screen where the handler names
  them and at each read until a comparison checks them (`screen_values::marks`).
  `Analysis::value_marks(file)` merges both, asked only when an editor colours a file.
  The language server sends each as a `variable` token with the `spent` or `unchecked`
  modifier.
- *The stub quick fix* (P0425, entry 2459): `trait_stub::edit` writes the trait's
  function, its signature as the trait declares it and an empty body, as the offerer's
  last member; `check_traits` and `check_mod` take the mod's files to place it.
- *A fourth core item:* none. The list's other editor entry (359, completing a screen's
  binding paths) answers from Manifold's screen check, so it is Manifold's.

**5. F2, a place built in code.** `Vec3(x: 1.5m, y: 0m, z: -2m)` builds the type the
profile gives the `place` role, by its name, one distance per axis (a bare `0` is any
quantity's), as the `cell` role's type is built from ints. Proved by the toy's
`conformance/core/places.pta` and Manifold's
`place_settings.rs::code_builds_a_place_from_three_distances` (the port's ring, run).

**6. `Coins.zero` in code** (the audit's D34, and the fuzzer's): read anywhere but a
var's starting value, a conserved type's `zero` was P0203, "there is nothing called
`Coins` here". It is now P0701, the code the reference names, saying it is only a var's
starting value and that `c.split(0)` gives an empty amount from one the code holds; any
other member of the type is P0206. The toy's mistake `zero_in_code` and a second P0701
example in the catalogue show it.

**Calls made overnight:**

1. **Brains move through the core's generic stores**, not a brain hook: asset data, a
   unit's `ext`, `exports`, with Manifold's extension traits over them. Any host's
   data-driven AI would use the same three.
2. **New hooks only where the question is host-neutral:** `data_refs` (what a rename
   follows), `value_marks` (what an editor marks), `names_fn` (what a build keeps). Each
   is asked by a core feature that has no Manifold in it.
3. **`exports` keeps a host's own tables whole** rather than a typed field per host
   need: the core never reads them.
4. **The asset role is named for the rule, `narrowed_carries`**, not for Manifold's
   players.
5. **`saved_kinds` is a role table, not a format change**, since no engine reads the
   reload shape; its words stay the host's.
6. **The place constructor is the `place` role's**, not `types.type_calls` (which calls
   a type's functions) nor Manifold's prelude (which has no constructors): a host with a
   place role gets it, with distance axes, the same as a setting's default.
7. **The modifiers are named for what the checker knows** (`spent`, `unchecked`), not
   `screenValue`: a host-neutral legend. Only token modifiers: the `Unnecessary` hint
   fallback is deferred (it would work the marks out on every check).
8. **The stub's body is empty, not failing:** the language has no "not written yet"
   statement, and a body that faults at run time would hide the gap until play; an empty
   body gives a check error at the one place left to fill (or none, for a function that
   gives nothing back).
9. **The marks are worked out on request** from the kept analysis, not cached with the
   check: the build pays nothing for them.
10. **`words::merge`'s dropped `event_roles` fixed** in passing.
11. **`Coins.zero` stays a starting value, with the code the reference names**, rather
    than becoming a value anywhere: an empty amount made from nothing would need every
    backend's ledger to take a mint of nothing (Manifold's engine's included), a change
    across repositories for what `split(0)` already gives.
12. **No new oracle baseline:** the capture differs from `baseline-7f714520.json` in no
    case; Manifold's moved brain messages kept their words.

**Deferred:**

- The `Unnecessary`-tag fallback for editors without custom modifiers (above).
- Manifold's decisions 415, 1047 and 2459 stay `not-built` in its proofs until an editor
  (the Studio's) colours the modifiers; its not-built page says what is built.
- Manifold's `tools/split_tests.py --check` stops on an untracked `enki/` checkout in
  that worktree (`enki/enki/src/server/mod.rs`), not on anything tracked.

**Commits** (core, on `exp/agnostic-s25`, rebased onto `exp/agnostic-core` 5620266d,
stage 24's head, not pushed): `b55e3e6a` syntax: the game-word guard counts Manifold's
brain words; `c0445c60` sema, host, db, lsp: brains leave the core, asset kinds and saved
kinds become profile roles; `89b03dbb` sema: a host's place type is built from
distances; `d141bdca` lsp: spent and unchecked values marked for the editor, and P0425's
fix; `a71149b0` format; `c5b070e5` decisions: the reload decision's proof; `399ebe6e`
docs: hosts.md and the status page; `cea4799c` sema: `Coins.zero` in code is P0701; and
this log.

**Verification:**

- `cargo test --workspace --no-fail-fast` once, after the rebase onto stage 24: 120 test
  binaries, 598 passed, 0 failed, 1 ignored (stage 24's doc example). Earlier runs on
  `249a8dc3` and `7dcfa00e` found one failure, the reload decision's proof naming the
  renamed test, fixed (`c5b070e5`). While iterating: the toy's conformance, reference,
  decisions and editor tests; patina-lsp and patina-db.
- clippy `-D warnings` (`--all-targets`) on patina-sema, -db, -lsp, -host, -toy,
  -backend, -interp, -syntax and -depth; `cargo fmt --all`; `split_tests --check`;
  `git diff --check`: clean.
- The game-word guard: 122 before (the brain words counted, `b55e3e6a`), 3 after.
- Codes with no example: 14 of 270 (17 of 273 before; P0487 to P0489 moved to Manifold
  with an example each).
- The oracle, once on the final core: Manifold's release CLI (`40dcb55` with this stage's
  Manifold changes) built on this core through `tools/link-core.sh`, against
  `baseline-7f714520.json`: no difference in 261 cases (the engine input is
  `engine-interop` `10a5124188`, so the records compare on outputs only). Also no
  difference before each rebase. No new baseline.
- Manifold, on the linked core: `cargo test --no-fail-fast -p patina-manifold -p
  patina-manifold-db-tests`, 232 test binaries, 1,757 passed, 0 failed (the reference
  index was regenerated for P0701's new source file; it was the one failure of the
  first run); `patina`'s `lsp_tokens`, 3 passed; clippy `-D warnings` on patina-manifold,
  -db-tests, patina, patina-corpus and -ir-tests; `cargo check --workspace
  --all-targets`. Its full workspace and e2e/manifold didn't run (no format the engine
  reads changed).
- Manifold commits on its `exp/agnostic-s25`, pinned by hand (rev lines only) to this
  log's commit, which is not pushed.

### Stage 24b: releases on a host of instances, and the net runner's mods and timers (2026-12-08)

The last two generic-host items stage 24 left, on `5620266d`, rebased onto `e9f3d6cc`
(stage 25; no conflicts). Both built; the status page's deferred list no longer names
them.

**Built:**

1. **`upgrade` on a host of instances** (P0986 lifted where the host releases). A host
   of instances names the export it calls when it releases,
   `guest.instances.upgrade` (`func(handle: u64)`, checked at load); the net host
   names `upgrade`. On such a host (`Releasing::Copies`) each unit's saved part is all
   its vars, versioned in the shape ledger as any part is, and every encode of a copy
   ends with a typed record of the version it was kept at (`state::VERSION_RECORD`,
   `--version`; decoders carrying vars by name skip it). The `upgrade` export loads a
   carrier's copies and, for each whose record is older than the build's, runs the
   unit's `upgrade(old)` there, `old.x` read from the copy's own record of `x` (numbers,
   bools and text, `releases::old_readable`; another type, or a type the release
   changed, reads as none), then saves it at the new version. The interpreter tier does
   the same over its worlds (`InterpMods::release`, a new module of `patina-toy`).
2. **Several mods, versions and timers on the net runner.** A net program is one mod
   with later versions (`// next version`, each built against the ledger the one before
   recorded) or several mods (`// mod <id> uses …`, through the toy's
   `mods::build_all_on`/`analyse_all_on`, now taking a backend); `run::build::Program`
   holds them with the router of each version. A part of several mods is named by its
   mod (`bells::Bell`), a body too (`lamps::Lamp.report`). Each beat runs every `on
   beat`, then the timers due (`ticks_at(10)`, as the toy works them out), then each
   mod's paused calls due on each node. The plan gains `release N`. wasmi and wasmtime
   keep a pool for each mod; what a module asks of the host is the innermost run's mod
   (`Router::innermost`), so copies, wakes, keys and site tables are by mod; `mods.raise`
   reaches the other mods' `hear` about the same node.
3. **Conformance on three tiers:** `conformance/net/release_upgrade.pta` (a field
   renamed through `upgrade(old)`), `release_refused.pta` (an upgrade that faults on one
   node refuses the release; the next release takes up the version after),
   `release_waiting.pta` (a paused call outlives a release), `mods_events.pta` (calls and
   events between two mods' parts on the nodes), `timers.pta` and `mods_timers.pta` (two
   mods' timers and paused calls, across a reload). The fuzzer's net campaign builds
   through `Program` (`crates/patina-fuzz/src/net.rs`) and still `#[path]`-includes the
   wasmtime tier.
4. **Docs:** `hosts.md` (Releases and upgrades, the guest table, the lacks), the net
   README, P0986's page, the status page, and a new decision (Saved state across
   versions) proved by the three release programs; `decision-proofs.md` regenerated
   (149 of 153 proved).

**Calls made overnight:**

1. **The release is eager and the host's, through an export, not a flag on the entry.**
   The plan had the entry told `release: bool` and the first load upgrade the copy. An
   export the host calls per carrier when it takes up a build keeps every run's entry
   unchanged, lets a swap never upgrade (nothing calls it), and lets a host do it lazily
   instead (call it before a carrier's first run): it is idempotent, since an upgraded
   copy is saved at the new version.
2. **The version record is in the copy's bytes**, a record like a var's under a name no
   var can have, so no host keeps anything new and an old reader skips it.
3. **An upgrade that traps refuses the release**, all or nothing: every copy put back
   (one transaction level over the whole release), the version running runs on, and the
   refused version is skipped, as the toy's declined swap is. The transcript says
   `~ the release is refused: node N's upgrade faulted: <where and why>`; lines an
   undone upgrade logged show marked `undone: `. On wasmtime the tier makes fresh
   instances after a refusal (a trap leaves the store's instances unenterable).
4. **Releases and upgrades only where the host declares them.** A host of instances
   without `guest.instances.upgrade` keeps P0986 and no saved parts; with it, every var
   is persisted (`Persisted::Any`), so `keeps_nothing` never refuses there.
5. **A net program of several mods releases none** (an error at build): the plan's
   `release` takes up the first mod's next version only, which is what the conformance
   needs; several mods' releases wait for a host that ships them.
6. **Parts are carried by (mod, name)**, not index, so a release that reorders or adds
   parts keeps the plan's nodes; finding and `with` read the names across all mods.
7. **A host import means the innermost run's mod** (`Router::innermost`) rather than a
   linker for each mod: one linker serves every pool, and a `serve` into another mod
   saves that mod's copies.
8. **An interpreter raise names the world's carrier** (`Sent::Raised.handle`), so a
   hearer runs about the node the event was raised about, as on the built tiers.

**Deferred:**

- The net fuzz campaign stays one mod (done in the addendum below).
- A copy that was never saved before a release was upgraded by the interpreter and
  not by the built tiers (fixed in the addendum below).

**Commits** (core, on `exp/agnostic-core`, rebased onto `e9f3d6cc`, not pushed):
`50be7cbf` net: upgrades on a host of instances, several mods and timers on the net
runner; and this log with the docs.

**Verification:**

- `cargo test --workspace --no-fail-fast` once, after the rebase onto `e9f3d6cc`: 598
  passed, 0 failed, 1 ignored (stage 24's doc example). While iterating: patina-net's
  conformance (13 programs on three tiers) and loads, and the tests of patina-link,
  -toy (its conformance, reference, decisions and kept-state tests among them) and
  -host.
- clippy `-D warnings` (`--all-targets`) on patina-host, -link, -toy, -net and -fuzz;
  `cargo fmt --all`; `split_tests --check`; `git diff --check`: clean.
- **No oracle run:** nothing Manifold compiles changed what it emits. The changes are
  in the generic backend (`patina_link::generic`, and `state`'s encoder, which only the
  generic backend calls), the toy, the net host and the fuzzer; `patina-host` gained an
  optional `guest.instances.upgrade` that Manifold's description doesn't name, and
  Manifold builds no `GuestInstances` itself. The baseline stays
  `baseline-7f714520.json`.

**Addendum (the same night).** Two follow-ups to the deferred list:

1. **A copy never kept is no older copy, on every tier.** decisions.md says an upgrade
   runs "once per kept copy from an older release", and a store that keeps no version
   "has no older copy", so the built tiers were right: a node whose part never ran has
   no bytes at the host, and a release starts it fresh. The interpreter now keeps what
   the host would: a world's copies are kept once a run about its carrier is kept (a
   run, a resume, a delivery, an event heard, a release's upgrade run), or a call served
   there returns inside a run that is kept (`Mods::kept`, `touched`); a release
   upgrades only kept worlds, keeps the others at the new version, and a refused one
   puts the set back. `conformance/net/release_unsaved.pta` proves it: node 2's part
   never ran and isn't upgraded; node 3's was kept by a call served there and is.
2. **The net fuzz campaign writes several mods** (`Program::mods`, about a third of the
   programs of several parts): part `k` is mod `m<k>`, using the mods of the parts
   after it and naming them by their mod. Its handlers and waiters then call only its
   own part and those after it, and wait only for its own part's events (waiting for
   another mod's part's event is P0820, not built). The shrinker tries the program as
   one mod. `docs/fuzzing.md` says so.

**Verification:** `cargo test -p patina-toy -p patina-net -p patina-fuzz`, 78 passed
(the net conformance now 14 programs on three tiers; the net fuzz campaign's 120
programs and the generator's 20 cases, several mods among them); then `cargo test
--workspace --no-fail-fast` once, 598 passed, 0 failed, 1 ignored. clippy `-D warnings`
on patina-toy, -net and -fuzz, `cargo fmt --all`, `split_tests --check` and `git diff
--check`: clean. No oracle run (the toy, net and fuzz crates only).

### Stage 32: lists and maps by their parts' names, and the fuzzers' findings (2026-12-08)

The last step before playtesting. Three pieces: every `patina-wire` read bounded, the
`Coins.zero` finding checked, and a data-only host's saved state carrying what lists and
maps hold by their parts' names.

**What was built.**

1. **Every read of `patina-wire 1` is bounded.** `Reader::length` (a text's bytes, a
   list's items, a map's entries) refuses a length longer than the bytes left after it
   (`Error::End`), and `Vec<T>` reserves the length it read, now bounded by the input.
   The specification (`patina-wire`'s table, `docs/reference/value-encoding.md`) says a
   list's item takes a byte or more; a map's key always does. Patina refuses where such
   a list would cross to another mod: `Ty::takes_no_bytes` (unit, a struct of no fields,
   or of fields that take none), and `crosses_as`/`travels_as` refuse a list of one
   (P0215, with an example in `errors/p02a.md`). `tests/wire.rs` reads `Vec<()>` and
   `Vec<Empty>` with the other laws again, and
   `a_list_of_nothing_reads_no_further_than_its_bytes` keeps the reproducer.
2. **`Coins.zero` in code is P0701 already.** D34 (`cea4799c`) landed six minutes after
   the fuzzing doc recorded the finding. The fuzzer's exact form (`return Coins.zero` in
   a function of a mod with `pub stock Coins`) is now the toy mistake `zero_returned`.
   The ledger generator stays on `Coins.mint(0, reason: "none")`, because `Coins.zero` in
   code is the error the reference names.
3. **Lists and maps carried by their parts' names.** `patina-state 4`: a list's items
   and a map's keys and values go across a swap or a saved game's load by the names of
   their structs' fields and their enums' cases, as a var's do.
   - *Format* (`patina_link::state::keyed`, `keyed/rows.rs`): a var or a part whose type
     holds a struct or an enum anywhere (`keyed`) is a count (a varint) and each item's
     parts by name: a struct's fields as records, an enum as its case's name. The plain
     ones (`[int]`, `[string: int]`) keep the shared cell codecs. Record heads lost their
     reserved overhead: every keyed value is sized exactly before it is written.
   - *Reading* (`decode_rows`): each item is decoded into fresh rows. An item has no
     starting value of its own, so a part with nothing to carry and no default around
     it (a case its enum lost, a new field with no default, a retype with no default)
     loses the item, which drops out of its list or map, as an entity that is gone does.
     A map's entry whose enum key a kept entry already holds (two cases renamed into
     one) drops out too, the first kept; a map with no entry kept is no rows.
   - *Notes* (`patina_link::carry`): items and entries get paths (`Den.posts[].seen`,
     `Den.counts[key]`), and `Carried::DropsOut` says when a part makes items drop out
     (`loses()` is true).
   - *Interpreter tier* (`patina-toy`'s `run/interp/swap.rs`, new `swap/rows.rs`):
     values are copied deeply between worlds (text, lists' and maps' rows), and lists and
     maps of structs and enums are carried item by item, the same as the built tiers.
   - *Proofs:* `conformance/core/swap_lists.pta` (three tiers: a struct list given a
     field with a default and a field widened, enum lists and maps with cases moved,
     renamed into one, and lost, a list in an optional struct, a new field with no
     default dropping every item, a plain list kept) and `conformance/net/release_lists.pta`
     (a release on the net host carries a list and an enum-keyed map on every node).

**Calls made.**

- *The wire rule: a length is at most the bytes left.* The simplest rule that bounds every
  read: it needs no type information, adds no error variant, and changes no byte Patina
  writes, so the format stays `patina-wire 1`. Its price is that a list of items that
  take no bytes can't be read, so the specification says a list's item takes a byte or
  more, and the checker refuses such a list where it crosses between mods. Rejected: a
  cap on a length (arbitrary, and still a long loop), and counting zero-byte items as
  bytes (a reader would need the item's type to know).
- *`Coins.zero`: no checker change.* It was already fixed by D34; the finding is kept as
  a second mistake, and the generator keeps `mint(0, …)`.
- *Lists and maps change the generic saved state only.* The cell codecs Manifold's
  engine shares (its parts and postcard schemas) are untouched: Manifold carries part
  records by its own schemas, so the engine and the core still speak one format and no
  protocol bump is needed. The generic state's magic is now `patina-state 4`; state of 3
  reads as none, once (no reader for the old format).
- *An item that can't be carried drops out*, rather than the whole var starting again
  (the old rule) or the item being kept half-made. A list or map is a collection of
  things, as a world's entities are; losing one keeps the rest, which is what a player
  expects of an inventory after a case was removed.
- *A field's default is the starting value inside an item.* A new field with a default
  is filled; with none, its items drop out, and the note says so before the swap.
- *Duplicated enum keys keep the first.* Two cases renamed into one would give a map two
  entries with one key; the first in the saved order stays, so the result doesn't depend
  on a hash.
- *The engine's pins stay.* The engine pins the core and Manifold together (one copy of
  each core crate); moving its core pin needs a pushed Manifold commit, which is the
  integrator's.
- *`Carried::DropsOut`, not `ItemsDrop`.* The core's game-words guard counts `item` in a
  new identifier as Manifold's word; the note is named for what becomes of the item.

**Commits.** Core: `fd8d46b1` (wire bounds, P0215 for lists of empty structs, the
`zero_returned` mistake, fuzzing findings), `cfd58ddd` (lists and maps by their parts'
names, `patina-state 4`), `20d74f44` (the note's name), and this log. Manifold `3819d6a`
pins the core at `20d74f44` (`Cargo.toml`, `e2e/manifold/Cargo.toml`,
`bench/rust-guest/Cargo.toml` and the workspace lock: its diff is the patina-lang
source revisions alone, confirmed with `--locked`). No engine commit: nothing the
engine reads changed, so no protocol bump.

**Verification.**

- Core, while iterating: `cargo test` of patina-toy and -link (the toy's conformance on
  three tiers, its reference and decisions tests among them), then of patina-sema, -fuzz
  (the default bounded run), -wire and -net, 87 passed in the second group; patina-net's
  conformance with `release_lists`; patina-syntax's `game_words` after the rename.
- Core, once at the end: `cargo test --workspace --no-fail-fast`, 598 passed, 1 failed
  (`game_words`: the `ItemsDrop` name, fixed in `20d74f44` and rerun: 3 passed), 1
  ignored. clippy `-D warnings` (`--all-targets`) on patina-wire, -sema, -link, -toy,
  -net and -fuzz; `cargo fmt --all`; `split_tests --check`; `git diff --check`: clean.
- Manifold: `cargo test --locked -p patina-manifold -p patina-manifold-db-tests`, 1801
  passed, 0 failed. `e2e/manifold`'s `horde_port`, 10 of 10 (its lock, uncommitted as
  before, resolves the engine's core at `a366c3a2` beside Manifold's `20d74f44`: two
  copies until the engine's pins move).
- **Oracle:** `s32` (this stage's compiler, `target/oracle/patina-s32.exe`, on engine
  `615ddea48a`) against `s31`: no difference in 262 cases. No Manifold program crosses a
  list of an empty struct, and Manifold builds no generic saved state.

**Deferred.**

- *The engine's pins* (core `a366c3a2`, Manifold `335d02c8`): they move together once a
  Manifold commit that pins `20d74f44` is pushed; moving the core alone would build two
  copies of each core crate in the engine.
- *Bevy's pin* (`a366c3a2`): another agent works in that checkout.

### Stage 35: waits through a handle, and waits for another mod's event (2026-12-08)

Two gaps in the core's handling of waits, found while building mods on the Bevy host
(stage 33). The owner asked for every language loose end to be closed before
playtesting. Worked on `exp/bevy-mods` (from `a366c3a2`), beside stage 32, which
changes the wire reader and the cell codecs elsewhere.

**Gap 1: a call that waits through a handle.** Whether a function waits is part of its
signature, settled before any body is checked, from the calls each body makes as
written. A call through a value (`if let b = e.Bell? { b.toll(3) }`, or a var that
keeps a handle) names no unit, so it was never counted. A `start` of its caller gave
P0813, a direct call trapped, and the checked form (`bell.Bell.toll(3)`) worked.

- The wait analysis moves out of `items.rs` into its own module, `patina_sema::waits`.
  A written call is `CallTo::Own`, `Named` (a need, or a unit by its name), or
  `Through` (a call on a value: only the body's check knows whose function it is).
- `waits::settle` works out a first answer from the written calls. A function that
  doesn't wait by them, but calls through a value some attached unit's function of
  that name that may wait, is **open**. Only the open functions are checked early;
  their typed calls (`Call`, `RemoteCall`) replace the guess, and the answer is worked
  out again. A function's calls never depend on which functions wait, so one round
  settles all, and a mod with no open function checks nothing early.
- The database (`patina-db`) and the interpreter's front end both call it after
  placed things and event values are known (both moved before it), with
  `runs::fn_syntax` finding a function's body.
- The handle form and the checked form are now allowed and refused in the same
  places, with the same codes: `start` takes the function, a handler that makes the
  call runs as a task, and a function that can fail and a `defer` refuse either.

**Gap 2: a wait for another mod's event** (`wait belt.carried` of a need from a mod it
uses, `wait d.Door.opened` of that mod's unit on an entity value) was P0820, not
built. It now builds on the generic path, so the toy, the net host and Bevy run it.

- **No new host capability.** A host that carries events between mods
  (`guest.mods.raise`, `hear`) and answers between runs (`guest.tasks.signals`) has
  everything the wait needs. Without both, the wait is `Lack::ModEventWaits`
  (P0981), refused at the event.
- **The checker.** `Limits::mod_event_waits` says a backend builds the wait. It is
  false by default, so Manifold's backend keeps P0820 (the owner's O4 decision of
  2026-12-04; patina-manifold's `p0820_a_wait_for_a_dependencys_event` stands), and
  the generic backend sets it. The wait is named as the event crosses between mods,
  `patina_sema::mod_event_name`: `<mod>::<Unit>.<event>`, whose FNV-1a hash is the
  event's id, from the dependency's interface alone.
- **The raising side.** The raising mod can't know which mods built against it wait
  for which of its events. So each event it tells other mods is also sent, with the
  same bytes, on `carrier_event_key(handle, id)`: the carrier it is about (0 on a
  host of singletons) and the event's id. The host hands it to each handle that
  listens, and drops it when none does.
- **The waiting side.** The pause listens on that key (`paused::waits`,
  `signal_or_own`): about the entity named, else its own carrier. A wait on an entity
  value also listens for that carrier's gone notice. Decoders are made for the
  dependencies' events the code waits for (`event_decoders` now takes them).
- **The interpreter tier** mirrors both sides: patina-interp's `Stub::mod_waits`, and
  the toy's mods runner, which sends the answer beside the raise.
- **Timing.** The event reaches the waiting call after the raising run ends, so the
  wait hears what is sent after it began. That includes an event raised by a call the
  waiting code made just before the wait, in its own run: it comes after that run.
  `waits-and-tasks.md` says so.

**Calls made:**

1. **Check only the open functions early**, not every body twice. The written calls
   settle most functions; only a function whose answer a call through a value could
   change is checked, and its result is not kept, since the early check's signatures
   may still change. The open set is a sure answer against a guess, so a mod
   without such calls pays nothing.
2. **The calls a check found replace the guess for that function only.** Other
   functions keep their named edges, which are exact.
3. **Send on the raising side, rather than enter waiters from `hear`.** A waiter-side
   design would need the host to enter every mod that waits about the handle. Bevy's
   `hear` enters only mods with a handler there, and the brief forbade changing
   Bevy's source. Sending on the raising side reuses the answer path every host
   already has. The cost is one `send` for each event told to other mods, made only
   on a host with signals, and dropped when nobody listens.
4. **Manifold keeps P0820, by a flag that defaults to false.** A backend says it
   builds the wait; the checker never assumes it. P0820's entry now lists every case
   it refuses (another mod's event where the backend doesn't build the wait, a placed
   thing's event, an unlisted host part's event, a block's code). No toy example: the
   toy and the net host build the first and have none of the rest.
5. **The event's name across mods is its id's spelling**, so the raiser's id and the
   waiter's key agree with no table between them.
6. **The net fuzz campaign waits for its dependencies' events too** (`Then::Event` of
   any part the mod may reach), where it waited only for its own.

**Tests added:**

- `patina-sema` unit tests for the written calls (`waits_test`).
- `patina-net/tests/handle_waits.rs`: five programs, the handle form against the
  checked form, with the database and the front end agreeing.
- `patina-toy/tests/handle_waits.rs`: the toy refuses both forms (P0984) and no
  P0813.
- `conformance/net/carrier_wait_handle`: started, a handler's task, a kept var; three
  tiers.
- `conformance/mods/wait_event`: toy, three tiers.
- `conformance/net/mods_wait_event`: a need, an entity value, `wait first`, a node
  gone; three tiers.
- `patina-toy/tests/interfaces.rs`: P0981 without signals or raise, P0820 on a backend
  that doesn't build the wait.
- `generic_limits`: the lack and the flag.

**Commits** (core, on `exp/bevy-mods`, not pushed): `2732763f` sema: a call that waits
through a handle makes its caller wait; `a1da4103` link: a wait for another mod's
event, on the generic path; and this log.

**Verification:**

- `cargo test --workspace --no-fail-fast` once, at the end: 608 passed, 0 failed, 1
  ignored. That includes patina-fuzz's default bounded run (`differential`,
  `net_nodes`, `never_crash`), the net conformance on three tiers, the toy's mods
  conformance, the reference and its error catalogue.
- While iterating: the tests named above, `patina-toy`'s `mods`, `interfaces` and
  `reference`, and `patina-net`'s conformance.
- clippy `-D warnings` (`--all-targets`) on patina-sema, -link, -interp, -toy, -net,
  -db and -fuzz; `cargo fmt --all`; `split_tests --check`; `git diff --check`: all
  clean.
- Bevy, on this core: 57 passed (55 before, plus the two above); clippy `-D warnings`
  (`--all-targets`) and `cargo fmt --check` clean.

**Bevy** (`exp/agnostic-final`, `af6825d`, not pushed; built against this core through
an uncommitted `tools/link-core.sh`, removed after, `Cargo.lock` put back):

- `tests/other_entities.rs` has a function whose one call that waits goes through a
  handle, started, and a kept var's handle.
- `tests/mods_events.rs` has a script waiting for another mod's event it needs, alone
  and as an arm of `wait first`.
- The README drops both from "What isn't supported yet". It names the gap that
  remains on Bevy: its `all` and carrier check answer from the calling mod's scripts,
  so another mod's script on another entity can't be found, called or waited on
  there. The net host shows that form working.

**Core files touched** (for the merge with stage 32):

- `patina-sema`: `waits.rs` (new), `items.rs` (the analysis moved out; `FnSig.calls`
  is `Vec<CallTo>`; `mod_event_name`), `lib.rs`, `runs.rs` (`fn_syntax`),
  `waiting.rs`, `limits.rs`, and `check.rs` (only `event_ref`'s foreign-event branch,
  and the new `mod_event_wait`).
- `patina-db/src/lib.rs` (the settle step); `patina-interp`: `front.rs`, `world.rs`.
- `patina-link/src/generic`: `events.rs`, `link.rs`, `mod.rs` (`limits`),
  `paused/mod.rs`, `paused/waits.rs`.
- `patina-toy/src/run/interp.rs`, `interp/mods.rs`; `patina-fuzz/src/net.rs`.
- None of the wire spec, the reader, the checker's `Coins.zero` code, or the cell
  codecs.

**Manifold, when it pins this core:**

- `crates/patina-manifold/tests/sema_review_items.rs:518` calls
  `patina_sema::items::mark_waits(&mut units)`. That is now
  `patina_sema::waits::mark_waits(&mut units, &Default::default())`.
- Two doc links (`dialect/client.rs:788`, `dialect/predict/mod.rs:8`) name the old
  path.
- `Lack` gained a variant and `Limits` a field; Manifold matches neither and builds
  its limits by `Default`.

**Deferred:**

- **The oracle wasn't run.** Manifold's limits keep P0820, and the settle step changes
  only which functions wait when one calls a waiting function through a handle, which
  before trapped or gave P0813. Run it with the Manifold pin above.
- **Bevy can't reach another mod's script on another entity** (above). That is a Bevy
  host change, outside this stage.

### Stage 36 (core part): a wait for another mod's event, named by what carries it (2026-12-08)

Manifold's stage 36 builds the wait stage 35 left refused there (P0820). Manifold's engine
already wakes a dependent's paused call on a dependency's `pub` raise (`tasks.pause-on`,
crossmod-1 E1), by the raise's own key: `<namespace>:<unit>.<event>`, as the raising mod
keys it. The generic backend's name across mods (`<mod>::<Unit>.<event>`) is a key no
Manifold raise has. So the name a wait listens for is the backend's to say.

- `Limits::mod_event_waits` is now `ModEventWaits` (`patina_sema::limits`), not a bool:
  `NotBuilt` (the default, P0820), `Sent` (the backend carries the event and names it
  across mods: the generic backend, so nothing of it moves) or `Raised` (the host wakes
  the call on the raise, named by `items::raise_name_in`, the raising mod's namespace:
  Manifold). `ModEventWaits::built` says whether either builds it.
- `items::raise_name_in(prelude, module, unit, event)`: `raise_name` in another mod's
  namespace; `raise_name` is it for the mod being built.
- The checker's `mod_event_wait` names the wait by the variant. `Lack::ModEventWaits`
  is asked either way (a backend whose host carries nothing still says so).
- Tests: the toy's support takes a `ModEventWaits` (`toy_with_mod_event_waits`, which
  replaces `toy_without_mod_event_waits`); `interfaces.rs` gains
  `a_wait_for_another_mods_event_is_named_by_what_carries_it` (`Sent` and `Raised`
  name the wait as each says); `generic_limits` asserts `Sent`.
- Docs: `waits-and-tasks.md` and P0820's entry say Manifold builds the wait on its
  engine's wake, and refuses the other three cases.

**Call:** the naming rides on the limits' one fact, who carries the event, rather than a
dialect hook or Manifold rewriting typed bodies: the same answer settles whether the wait
is built and what it listens for, and a host reads it from data, as it reads the rest of
its limits.

**Verification:** `cargo test --workspace --no-fail-fast` once: 610 passed, 0 failed, 1
ignored (stage 35's 608, this stage's naming test, and one more counted since); clippy
`-D warnings` (`--all-targets`) on patina-sema, -link and -toy; `cargo fmt --all`;
`split_tests --check`; `git diff --check`: clean. Manifold's side (its pin, its tests,
the oracle) is in its `docs/proposals/2026-12-08-mod-event-waits.md`.

### Stage 38: the core's names for units, and the host's words in P0212 (2026-12-08)

Two findings from writing mods on the generic hosts. The owner asked for every
language loose end to be closed before playtesting. Worked on `exp/core-names` (from
`2e2848c6`), beside stage 36.

**Finding 1: P0212 spoke Manifold.** `if let c: Entity with chimes.Bell = e` followed by
`c.Bell` gave P0212 with "a dropped item or an arrow" and "players carrying one", on
every host.

- The two phrases are now profile roles, `carrier without` and `carriers with`
  (`Words::phrase`, `surface::PHRASES`). Their neutral defaults are built from the
  host's carrier noun: "an entity without one", "an entity that has one" (the net host
  says "a node …"). The narrowing help names the host's carrier type
  (`if let x: Spot with Bell = …`).
- `c.Bell` after `with chimes.Bell` means the mod's own `Bell`, so the old message was
  also wrong about the cause. P0212 now says `c` has `chimes.Bell`, which is not
  `Bell`, and to write `c.chimes.Bell`.
- The qualified checked form already worked for access (`c.chimes.Bell.ring()`); it is
  the same path as `x.chimes.Bell?`. The reference (`modules.md`) now says how to write
  it.
- The game-words guard now reads prose: a string literal's words are counted against
  `PROSE` (player, arrow, coin, creature, screen, team, realm, brain, loot, inventory,
  mail, gizmo, brush), plurals too, `{placeholders}` skipped, as `prose:<word>` in the
  allowlist. 19 remain, each named in the test's docs with its reason (examples in
  the LSP's completions and the checker's help that a later pass can rename).
  P0412, P0906 and P0920's examples were renamed here.
- Found while writing the toy example: a narrowing's `with` on a host of singletons
  reached the link and failed as a compiler bug (P0990). It asks what `x.Bell?` asks,
  so it is now refused where `x.Bell?` is (P0984), for an `if let`, a loop's filter and
  a match arm.

**Finding 2: a unit's name on the wire was spelled as written.** The module named a
unit to `guest.find.all`/`near`, `guest.instances.load`/`save` and the carrier check
(`patina.has.<held>` through `load`) by its held name: `Bell`, or `bells.Bell` when the
mod or another dependency also has a `Bell`.

- **What the net host did before** (`conformance/net/mods_same_name`, three nodes:
  `bells::Bell`, `chimes::Bell`, and one with both and the user's own `Bell`): it kept
  each node's parts by bare name, dropping the mod. `world.all(Bell)` (the user's own)
  found all 3 nodes, other mods' `Bell`s included; `world.all(bells.Bell)` and
  `world.all(chimes.Bell)` found none; and `with chimes.Bell` was answered by whichever
  mod's `Bell` the node carried. The program printed `own 3, bells 0, chimes 0` and
  rang 900. It now prints `own 1, bells 2, chimes 2` and rings 342, on all three tiers.
- **The fix:** every name the module hands its host of a unit is its identity,
  `<mod>::<Unit>` (`patina_sema::unit_identity`; `UnitNames` in the generic link maps
  each held name to it). The IR's entry names (`patina.query.unit.<held>`,
  `patina.has.<held>`) stay held names; only the data passed to the host changes.
- The toy's mods runner and the net host's runners (interpreter, wasm, and the test
  component runner) key parts by identity (`Program::node_identities`). The link's
  wasm test hosts do too.

**Calls made:**

1. **The phrases are profile roles with neutral defaults**, not more nouns. A noun
   can't carry "a dropped item or an arrow"; a phrase role lets Manifold keep its
   wording and every other host get the carrier's.
2. **The guard counts prose by an exact list that only shrinks**, like game words. A
   word list over literals is crude, but it fails on the leak this stage found, and the
   allowlist names each remaining case.
3. **A dependency's unit is reached by the name the `with` wrote.** `c.Bell` stays the
   mod's own; the message points at `c.chimes.Bell`. Resolving `c.Bell` to the only
   `Bell` the `with` names would make the bare name mean different units in different
   places.
4. **One canonical identity, `<mod>::<Unit>`, on every generic wire.** It is the
   string the call ABI's `unit_id` already hashes and that `mod_event_name` builds
   on, so a unit has one name across calls, events, finds and copies. A string, not
   its hash: the WIT shapes stay `string`, a host can read it, and Bevy and the net
   host already said `mod::Unit`. The host splits at `::`; it never matches a bare
   name, so an unrelated mod's `Bell` is never taken for the dependency's.
5. **Asking after another mod's unit uses that mod's identity.** A host keeps each
   copy under its declaring mod, so `with chimes.Bell` asks after `chimes::Bell`.

**Manifold** (patina-manifold, read only here):

- Finding 2 doesn't reach it. Its backend maps `patina.query.unit.<held>` and
  `patina.has.<held>` to `component_type(namespace, snake(local name))` with the
  declaring mod's key namespace (`xcalls.rs` `foreign_has_fn`, `calling.rs`
  `query_component_fn`, `decls.rs` `snake`), which is already canonical, and it doesn't
  use `guest.find` or `guest.instances`.
- Finding 1 changes its messages unless its profile says them. When it pins this core,
  `crates/patina-manifold/prelude/surface.json`'s `words` needs
  `"carrier without": "a dropped item or an arrow"` and
  `"carriers with": "players carrying one"`. `db-tests/tests/coin.rs:220` expects the
  second.

**Bevy:** `HostState::owner_of` (`src/runtime/state.rs`) answered a dotted `mod.Name`,
else the own script, else the first dependency offering the name. With this core it
gets `mod::Unit`, so it becomes an exact lookup: split at `::`; the mod's own script
when the mod is the calling mod and has it; the dependency of that name in `uses` when
it offers it; nothing otherwise.
Made in `patina-bevy` on `exp/agnostic-final` (`bcc669f`, plus `d636fc2` for the
README's links; not pushed), pinned to `80f1d1eb`. `save` resolves the name the same
way and keeps only the calling mod's own scripts. Its README's "Calls made" line says
so.

**Tests added:**

- `conformance/net/mods_same_name`: three mods' `Bell`s on three nodes, found, checked
  and called by each spelling; three tiers.
- `conformance/mods/same_name`: the toy's own, `bells.Bell` and `chimes.Bell` as needs
  and searches.
- `patina-toy/tests/messages.rs`: P0212 in neutral words, and the sibling message
  against `b.belts.Belt` (no error).
- `patina-toy/tests/handle_waits.rs`: the narrowing refused (P0984) beside the handle
  form.
- `game_words`: what counts as prose.

**Commits** (core, on `exp/core-names`, pushed for Bevy's pin): `5b2bad50` sema: P0212
in the host's words, and which `with` a same-named unit means; `80f1d1eb` link: name a
unit to its host by its identity; and this log (not pushed).

**Verification:**

- `cargo test --workspace --no-fail-fast` once, at the end: 611 passed, 0 failed, 1
  ignored, including patina-fuzz's default bounded run.
- While iterating: patina-link, -toy, -sema and -syntax whole; patina-net whole.
- clippy `-D warnings` (`--all-targets`) on patina-sema, -link, -toy, -net, -syntax;
  `cargo fmt --all`; `split_tests --check`; `git diff --check`: all clean.
- Bevy on `80f1d1eb`: 68 passed, 0 failed, 4 ignored; clippy `-D warnings`
  (`--all-targets`) and `cargo fmt --check` clean.

**Core files touched** (for the merge with stage 36):

- `patina-sema`: `check.rs` (P0212's messages, the sibling check, `local_part`,
  `ask_carried` at the three narrowings, P0906/P0920 examples), `surface.rs`
  (`Words::phrase`, `PHRASES`), `items.rs` (`unit_identity`, P0412's example),
  `lib.rs`.
- `patina-syntax/tests`: `game_words.rs`, `game_words.allow`.
- `patina-link/src/generic`: `identity.rs` (new), `mod.rs`, `calls/mod.rs`, `find.rs`,
  `keep.rs`, `remote.rs`, `link.rs`; its tests `generic_instances.rs`,
  `generic_instance_tasks.rs`, `generic_remote.rs`.
- `patina-toy`: `src/run/interp/mods.rs`; tests `messages.rs`, `handle_waits.rs`.
- `patina-net`: `src/run/build.rs`, `interp.rs`, `wasm.rs`; `tests/support/component.rs`.
- Docs: `hosts.md`, `reference/modules.md`, the toy's and the net host's READMEs and
  WIT comments.

### Stage 34: Rust's side of the interop: amounts, traits, hearing and line tables (2026-12-09)

The interop items stage 23 left: a Rust mod could call and be called, but it could not
pass a conserved amount, declare or find a trait, hear another mod's events, or name
its source line when it trapped. Each now goes through the host's existing mechanism,
under the rules a Patina mod's follow, so the host gained nothing. Worked in the engine
(`exp/agnostic-interop`), with one core change and Manifold's pin.

**The core** (`d1f7d191`, pushed): `patina_wasm::debug::Writer` writes the debug
section's records one at a time, so a toolchain with no Patina module writes the same
section. `section` writes a Patina module's through it, with the same bytes.

**Manifold** (`d11abc1` on `exp/agnostic-reach`, pushed): pins the core at `d1f7d191`
(with stage 38). Its profile says P0212's two phrases in Manifold's words, so its
messages don't change.

**The engine:**

- **Line tables.** `cargo mod build` compiles the mod crate alone with line tables
  (`debug = "line-tables-only"` for its package only) and turns the DWARF line program
  into `manifold.debug` rows through the core's `Writer`:
  - a row's code address becomes its function and body offset, as the host's frames
    give them;
  - a file is the mod's own when its remapped path is relative and under the mod's
    root, and its id is the FNV-1a the SDK's labels already use;
  - each function with rows gets a record, and the name section gets readable names.

  A library's code inlined into the mod's own (a panic's machinery, an arithmetic
  helper) takes the line of the mod's call: the innermost inlined call whose call site
  is in the mod's files. So a panic names `src/lib.rs:40` above the runtime's frames,
  and a trap with no panic (out of fuel) is placed by the rows (`rust_trap_lines`).
- **Conserved amounts.** `Amount<K>` is a held amount whose kind `K` is a unit struct
  carrying its key, so it spells `amount <key>` and a `#[pub_fn]` taking or giving one
  gets Patina's signature. `#[pub_amount]` declares a kind of the mod's own, and the
  build writes its data file.
- **Traits.** `#[pub_trait]` declares a trait (its functions' signatures, `#[acts]`
  where one may change its offerer); `#[pub_fn(offers = Trait)]` offers a function of
  it. The SDK writes the trait declarations and offers that `declare_traits!` and
  `declare_calls!` carried by hand. The interface records are version 3 (amounts, trait
  shapes, offers), so the interface says `pub trait Weighs { … }` and
  `pub component Purse: Weighs`.
- **Hearing.** A bound mod's `pub event` becomes a struct in the bindings, and
  `hears!(system: [Event])` makes the handler declarations a Patina `on dep.event`
  handler makes.
- **Bindings.** `cargo mod bindings` reads a bound mod's amounts (a kind type), traits
  (a type with a `Remote` per function, and its shape) and events (a `Hearable`
  struct).

**Calls made:**

1. **An empty amount stands for Patina's "none".** Rust has no optional amount, so an
   amount of 0 holds no handle: a mint, take or split of 0 gives one, and a merge into
   one takes the other over. Patina refuses a merge into none; the result here is the
   same amount either way, and no host call is spent on nothing.
2. **A kind's key is at its type.** `Amount<K>` takes its key from `K: AmountKind`, so
   the writer spells it without a registry, and two mods' kinds are two Rust types.
   A kind from bindings is registered as foreign (`own: false`, named
   `<module>.<Name>`), so the writer names it by its key and never declares it.
3. **`#[pub_amount]` writes the kind's data file.** A Patina `pub amount` does, so a
   Rust mod's kind exists to the data stage the same way. The build refuses to write
   over a file the author wrote (the generated file says so in its first line).
4. **A Rust trait has no default bodies, and only components offer one.** A Patina
   offerer runs no Rust code, so a default has nowhere to run; struct offers stay
   Patina's (P0237 already refuses one from another toolchain).
5. **The writer checks an offer the way Patina checks one.** Every promise offered,
   each with the trait's exact signature, and a promise that isn't `acts` offered by a
   function that changes nothing (`computes_only`, or reads only). The host already
   enforces declared access, so this is where a mistake is cheapest to name.
6. **Hearing is declarations, not a new import.** `hears!` writes the script-event
   kind and a scope naming each key, exactly what a Patina handler declares, so the
   host's one rule (a mod hears a public event of a mod it depends on) covers both.
7. **A trait's events on its offerers aren't bound for Rust yet.** They need a
   `TraitEvent` record keyed by the trait and `raise-trait` from Rust; nothing in this
   stage needed them (deferred, below).
8. **Line rows go through the core's writer, not a second encoder.** One writer means
   one byte format, and the host reads a Rust mod's section with the reader a Patina
   run's uses.

**The proof** (`manifold-mod-test`'s `interop.rs`, a served session): three mods on one
entity. `call-provider` (Rust) declares `Coin` and `Weighs`, which its purse offers.
`patina-ledger` (Patina, a checked-in fixture) finds the purse with `world.all(Weighs)`
and calls `weight` through the trait (10), is paid 3 `Coin`s, refunds 1 (the purse burns
and counts it: 11), keeps 2, and raises its public `weighed(10)`. It declares `Mark` and
`Glows`, which its ledger offers. `call-patina` (Rust) hears `weighed` through its
bindings, finds the ledger by `Glows` and calls `glow` (7), takes 5 `Mark`s, splits 2 off
and burns them, and hands 3 back, which the ledger keeps.

**Deferred:**

- A Rust mod hearing a trait's events on the things that offer it, and raising one (a
  `TraitEvent` binding and `raise-trait` from Rust): no mod needs it yet.
- A Rust trait with a default function or events, and a Rust struct offering a trait:
  see call 4.
- A unique struct, a trait value or an item stack in a Rust signature: the bindings
  leave each out, named.
- A free function callable from Patina: an interface declares functions of units only.
- `patina-wire` on crates.io: the owner's.

**Commits:**

- Core (`exp/agnostic-core`, pushed for the pin): `d1f7d191` wasm: the debug section's
  records written one at a time (`debug::Writer`); and this log (not pushed).
- Manifold (`exp/agnostic-reach`, pushed): `d11abc1` pins the core at `d1f7d191`;
  `c54f537` e2e: the lock takes the engine checkout at stage 34.
- Engine (`exp/agnostic-interop`, not pushed): `c58d14def1` pins the core and Manifold;
  `5f526b931e` a Rust mod's trap names its line; `b62bf3ac92` a library's inlined code
  takes the line that called it; `01eb8bd057` the wasm-bindgen stand-ins in their own
  module (source size) and the line tables' types named; `45ec5b4a82` amounts, traits
  and events between Rust and Patina mods, both ways.

**Verification:**

- Core: `cargo test --workspace --no-fail-fast` once: 613 passed, 0 failed, 1 ignored.
  clippy `-D warnings` (`--all-targets`) on patina-wasm, `cargo fmt --all --check`,
  `split_tests --check`, `git diff --check`: clean.
- Engine, the touched crates only: cargo-mod (lib 109, bin 29, publish 8, round trip
  18, suite 14 and the scaffold test the canary covers), manifold-mod-substrate,
  -macros, -core and -types all pass; `interop` 1 of 1; server-state's `mod_calls*` 17
  (and the hand-run cost measurement, ignored); `rust_trap_lines` 1 of 1; the
  server-state gates (data reference, determinism guard, engine content, module
  layers, persisted components) 18; contract-describe (golden, `script_reach`, gate,
  frozen) 36; the layer guards, source size and tick-rate guard 34. clippy `-D
  warnings` on every touched crate and both test mods; `cargo fmt` and `fmt-standalone`;
  `check-standalone-locks`; the docs-site lint (148 pages); `./dev sdk-canary`: every
  step passed. No tick code changed, so no det-soak.
- The layer diff (`--layer-diff origin/next`) is `needs-approval` for entries,
  defaults and gate sources from the earlier mod-reach stages on this branch; stage
  34's commits touch none of them (no content entry, debt, default or gate).
- Manifold: `horde_port` 10 of 10 (a fresh `MANIFOLD_HOME`, muted). patina-manifold
  and its db-tests ran at the pin (1803 passed) and nothing in them changed since.
- **The oracle** (`target/oracle/s34.json`, Manifold's CLI at `d11abc1`, engine
  `45ec5b4a82`, against `s36.json`): no difference in 262 cases. Only the engine input
  moved (615ddea48a to 45ec5b4a82): stage 34 changes the SDK, `cargo mod` and test mods,
  not the contract or the host description a Patina build reads, and core stages 34
  and 38 move no Manifold program's output.

### Stage 39: Rust interop, the rest: defaults, trait events, trait values, unique structs and stacks, both ways (2026-12-09)

What stage 34 deferred, approved by the owner on 2026-12-09: everything crosses between
Rust and Patina mods, both ways, proven in a served session. Free functions stay out.
Worked in the core (`exp/agnostic-core`), Manifold (`exp/agnostic-reach`) and the
engine (`exp/agnostic-interop`).

**The core:**

- **A trait's default runs in its trait's mod** (`14fb28ff`). A dependency's trait's
  default is no longer compiled into each offerer. An offerer in another mod forwards a
  call of a default it leaves out through the host; the declaring mod has a defaults
  holder per `pub trait` with defaults, each default a function whose receiver is the
  offering thing, a bare call of a trait function in it a call through the trait on the
  thing. On the generic backend the router routes such a call to the trait's mod, or,
  when that mod is the caller, answers that it runs the default itself
  (`conformance/mods/defaults*.pta`). Interface version 3 writes `@default` before a
  defaulted function and none of its code.
- **Values hold defaults too, and trait values cross keyed** (`775a3e35`). A host that
  carries a struct's value to another mod gets a values holder beside each defaults
  holder (the receiver the trait's value). A trait value written to another mod is keyed
  `<namespace>::<Name>` by its struct's mod, its fields after their length, so any mod
  receiving it calls through it.
- **Another toolchain may declare it all.** A unique struct, a struct offering a trait,
  a unit leaving a function to its trait's default, a trait's events: P0235 and P0237
  are retired; only code is refused (P0239).
- **Stage 39's fixes.** Another toolchain's offers are checked alone
  (`items::check_unit_offers`), and a trait event's thing is written untyped (P0503's
  words and help) (`3a08326c`). A defaults holder's mistakes are said once, and a
  unit's forward is built only where its mod calls it (`11cf43c8`). The holders come
  before editor code (`d0959b45`). Docs: interfaces version 3, value encoding (keyed trait values,
  unique structs), items (defaults, trait events, no coercion at a return), the status
  page and the Deferred lists.

**Manifold** (`exp/agnostic-reach`, pushed): a mod serves each default of its `pub` traits
under the engine's default offer (a thing receiver) and value default offer (a
struct's value), and offers nothing for a forward. Every struct offering a trait other
mods name is offered to the host, and a trait value crosses keyed. An item leaving a
dependency's default is refused: a stack is no thing, so a default has no receiver to
call back. `e2e/manifold/tests/defaults.rs` proves it on the engine. Its tests read the new rule
(an offerer's surface, offers and bytes without a copy of a dependency's default;
`call-struct` bytes length first; interface version 3), and `brushes_build` builds a mod
with editor code and a trait's defaults. The pin moves to `d0959b45`.

**The engine** (`exp/agnostic-interop`, not pushed):

- **Defaults.** The host reroutes a call of a method an offer leaves out to the trait's
  declaring mod, on the trait's default offer (`default_offer_id`, a thing receiver) or
  value default offer (`value_default_offer_id`, a struct's value).
  `call-struct`'s arguments start with the struct's bytes, their length first
  (protocol note `call-struct-self-length`). `#[pub_trait]` takes `&self` default
  bodies; the SDK serves them under those offers, and a Rust declaring mod's receiver
  runs its own default locally for an offerer that leaves it out.
- **Trait events.** `#[pub_trait(events(…))]` and `#[trait_event(Trait)]` declare
  them; `raise_on(entity, component)` raises one (`raise-trait`), reading the durable
  id. Bindings give each a `Hearable` + `TraitEvent` struct in the trait's module, which
  `hears!` names.
- **Structs offering a trait.** `#[pub_struct(offers = Trait)]` on an impl of `&self`
  methods; the value crosses as `TraitValue<T>`, keyed, and a call through the trait on
  it is a `call-struct` to its mod. `Thing<T>` is a thing of a trait no struct offers.
- **Unique structs and stacks.** `#[pub_struct(unique)]`, `Unique<T>` (not `Clone`; a
  drop traps the run) and the SDK's `ItemStack`, which bindings now give the host's
  stack. A call hands its arguments on only when the function answered: `call` drops
  them when it did nothing (so a unique value or amount among them fails the run),
  `call_keeping` / `call_on_keeping` hand them back.
- **Platform domains on a Rust function.** `#[pub_fn]` takes the domain clauses a
  system does (`entity(read)`), declared as a Patina function's are
  (`function_domains`): `raise_on` needs the entity's durable id, and a function had no
  way to read it.
- **Interfaces and bindings.** Interface records version 4 (struct shapes, trait
  defaults and events, the names traits are written by); `cargo mod` reads and writes
  interface version 3 (`@default`, `pub unique struct`, `pub struct S: T`, trait
  `event` lines, `trait <key>` and `thing <key>` types). The "left out" notes for
  unique structs, trait values and item stacks are gone.

**Calls made:**

1. **A trait's default runs in its trait's mod, in both languages** (the owner's
   decision, 2026-12-09). Until now a Patina default was compiled into each offerer, so
   it ran as the offerer's own code, with the offerer's access, and a Rust offerer had
   none to run (stage 34, call 4). The finding: a default's code then belonged to every
   dependent's build, its access was whatever the offerer had, and a fix to it shipped
   only when every offerer rebuilt. Now the declaring mod runs it, with the offering
   thing as its receiver, which it reaches only through the trait's functions and the
   host; an offerer elsewhere has a forward. One rule for both languages; a core
   change, so the pins moved.
2. **A forward exists only where it is called.** A unit's forward is built only when
   the mod's own code calls the function (or it is `pub`): otherwise the host's
   reroute answers a caller elsewhere, and the forward would cost a call through the
   trait for nothing. A struct's forward stays: a call on its value in its own mod
   answers with it.
3. **A holder's mistakes are said once.** The defaults holders (a thing's and a
   value's) are checked like units, so a default reading a name its trait doesn't
   promise said P0203 twice beside the trait's own P0435. The holders' diagnostics are
   now weighed against what the trait's default already says, and against each other.
4. **A trait value crossing mods is keyed by its struct** (`<namespace>::<Name>`, the
   fields after their length): the receiver calls through it with `call-struct` to the
   struct's mod, whatever mod it came from.
5. **A struct's bytes go length first in `call-struct`** (protocol note
   `call-struct-self-length`): the callee reads its own value without knowing a
   dependent's fields.
6. **The unique modifier stays on the surface** (`pub unique struct`): a dependent
   hands a unique value over and never copies it.
7. **Another toolchain's offers are checked alone.** `check_traits` checked a foreign
   interface's offers against the dependent's structs too, so a dependent with a
   struct of the same name failed (`items::check_unit_offers`).
8. **No trait coercion at a return.** Returning a struct where a trait value is
   promised stays P0301. A parameter of a trait's type takes any struct offering it;
   a result is written as its own type, and the caller hands it on where the trait is
   wanted, so a function's surface says what it gives.
9. **An item can't leave a dependency's default.** A stack is no thing, so a default
   has no receiver to call back; an item offering a trait offers every function.
10. **A Rust call hands its arguments on only when the function answered.** `call`
    drops them when the callee did nothing, so a `Unique` or amount among them fails
    the caller's run (nothing duplicated); `call_keeping` / `call_on_keeping` hand
    them back, and a callee's trap traps the caller's run (nothing lost).
11. **A Rust declaring mod runs its own defaults locally** for an offerer of its own
    that leaves one out; the host reroutes only between mods.
12. **A Rust `#[pub_fn]` takes domain clauses** (`entity(read)`), declared as a Patina
    function's are: `raise_on` reads the entity's durable id through `ref-of`, and a
    Rust function ran with no platform domains at all.
13. **P0503 names a trait event's thing as a thing.** `on Trait.event(t, …)` takes
    the thing untyped; written with the trait as its type, the message said "a value
    of `T`" for both sides.
14. **The holders are units of the game.** They go in before the mod's editor units,
    which keep their place last [E1]: a mod with both (base-logic, with its hinge's
    gizmo and `Freezable`'s default) failed Manifold's order rule (P0990), which the
    oracle found.

**The oracle** (`target/oracle/s39.json`, Manifold's CLI at `d0959b45`'s pin, engine
`exp/agnostic-interop` with stage 39's work, committed since as `385779e7c9`, against
`s34.json`): 153 of 262 cases differ,
all from the compiler. The stage 36 CLI against the same engine and base
(`s36-bin-s39-engine.json`) gives no difference from `s34.json`, so the engine input
moves nothing. The 153:

- **139 components of the same size and nothing else.** The bytes that differ are the
  sha256 the source table keeps of a dependency's interface (`deps/base-logic.pta`,
  `deps/base-quests.pta`), whose defaults interface version 3 writes `@default`
  without their code (checked byte by byte on `conformance/A1`: 64 bytes, two hashes).
- **A trait's mod serves its defaults** (larger): base-logic 49,506 → 52,876 (`Burnable`'s,
  `Freezable`'s and `Powered`'s defaults, for a thing and for a value), base-quests 166,349 →
  174,990, `conformance/X3#base` 7,350 → 11,385, `09-freeze-spell#base` 7,261 →
  10,200 (the contract gains the holders' entries: 680 → 709 bytes).
- **An offerer compiles no copy of a dependency's default** (smaller):
  `X3#emberrails` 20,115 → 19,617, `X3#frostbelts` 13,999 → 13,599, `X3#frostcraft`
  36,068 → 35,646, `mods/patina-belt` 29,347 → 28,979 (one check fewer each).
- **The questbook example declares `QuestTask`** (two defaults): it serves them, four
  checks more, 91,073 → 94,220.
- **A struct offering a dependency's trait is offered whole** (larger, fewer checks):
  `conformance/Q1`, `Q2`, `Q5` and `Q7`. Each struct offering
  base-quests' `QuestTask` or `QuestReward` is offered to the host for every function
  it has (its value may reach another mod as the trait), and a default it leaves out
  is a forward, not a checked copy (Q5: 24 checks to 9, the same 24 lowered).

**Deferred:**

- **Quantities and `text` in Rust bindings.** A bound signature with a `distance`,
  `time` or other quantity, or Patina's `text`, has no SDK type to spell it: the SDK
  has no unit types, and choosing them (newtypes or a units crate, and how they
  convert) is an SDK design of its own, not a carrier for the interop.
- **Free functions callable across toolchains:** the owner's decision; an interface
  declares functions of units only.
- **A struct carried by the generic backend** (P0984): the generic backend's
  `call-struct` path is Manifold's only; the core's own host has no data structs to
  carry. Its plan is on the status page.
- **`patina-wire` on crates.io:** the owner's.
- **base-logic's prebuilt component in the base checkout** is older than the engine's
  mod-reach payloads (`entity-op`), so e2e `base_traits` refuses to boot it until the
  base library is rebuilt against this engine. Not this stage's: no stage 39 commit
  changes a payload shape.

**Commits:**

- Core (`exp/agnostic-core`, pushed for the pins): `14fb28ff`, `775a3e35`,
  `3a08326c`, `11cf43c8`, `d0959b45`; and this log.
- Manifold (`exp/agnostic-reach`, pushed): `55fc565` a trait's defaults run in its
  trait's mod, trait values cross keyed; `812b982`, `022d627` and `d0fea7a` the pins
  and the tests that read the new rule; `6f4dfa7` the e2e lock.
- Engine (`exp/agnostic-interop`, not pushed): `6031844b02` a method an offer leaves out
  runs its trait's mod's default; `12b8e0b7d1` that route in the defaults module
  (source size, ceilings lowered); `2a77d1aadf` the SDK and `cargo mod`; `385779e7c9`
  the pins, test mods, fixtures and the interop proof.

**Verification:**

- Core: `cargo test --workspace --no-fail-fast` 618 passed, 0 failed, 1 ignored (at
  `11cf43c8`); patina-toy and patina-db again at `d0959b45`, all passing. clippy `-D
  warnings` on patina-db, -sema and -toy (`--all-targets`), `cargo fmt --all --check`,
  `split_tests.py --check crates`, `git diff --check`: clean.
- Manifold at the `d0959b45` pin: the workspace 2165 passed, 0 failed, 3 ignored. e2e
  with `--locked` against the engine checkout: defaults 1, `horde_port` 10, crossmod 24.
- Engine, the touched crates: `interop` 3 of 3; server-state's `mod_calls*` and gates
  (data reference, determinism guard, engine content, module layers, persisted
  components) 35, 1 ignored; cargo-mod 181; manifold-mod-substrate, -macros, -core and
  -types 235; manifold-wasm-host-core 393; manifold-wasm-host's suite 208 (with
  `rust_trap_lines`); contract-describe 36 (the contract description regenerated for
  `call-struct`'s doc); the layer guards, source size and the rest of
  manifold-test-support 88; the tick-rate tests 6. clippy `-D warnings` on every touched
  crate and both test mods (native and wasm32); `cargo fmt`, `fmt-standalone`,
  `check-standalone-locks` (7 current), the docs-site lint (148 pages), `git diff
  --check`. `./dev sdk-canary` (at `385779e7c9`): every step passed.
- The layer diff (`--layer-diff origin/next`) is `needs-approval` for the earlier
  mod-reach stages' entries, defaults and gate sources (`manifold-server:script-walk`,
  `manifold:shown-to`, five changed justifications, the `manifold:command` default,
  `engine_content.rs` and `engine_registry_probes.rs`); debt 0 to 0. Stage 39 touches
  none of them.
- The games: `manifold-dedicated` and `manifold-launcher` at `local-release`;
  `play-patina.ps1 circuit -Check` and `horde -Check` each listened and ran 30 s with no
  script problem (horde's one log line is a tick over budget in the console at boot);
  `patina check` of Circuit TD (`circuit-screen-open`, `agnostic`) builds clean (148
  KiB).

### Stage 40: base_traits, struct values on the generic backend, quantities and text in Rust (2026-12-09)

Three items stage 39 left open, approved by the owner on 2026-12-09. Worked in the core
(`exp/agnostic-core`), Manifold (`exp/agnostic-reach`), the engine
(`exp/agnostic-interop`) and the base library (`exp/agnostic-base`).

**1. e2e `base_traits` passes.** The cause was a stale build: base-logic's committed
component predated the engine's mod-reach payloads (`entity-op`), and nothing about the
source was wrong. Rebuilding the base packs that hold code (base-items, -logic, -player,
-quests, -teams, -vitals) against engine-interop with the current compiler fixed it.
The rebuild is repeatable: `e2e/manifold/rebuild-base.sh [pack]` runs an ignored test,
`base_release::build_the_base_packs_that_hold_code_for_the_linked_engine`, which builds
each code pack to ship (`Session::ship`) without releasing it and checks that the base's
shape ledger is unchanged. The release tool refuses here, rightly: base-items' interface
grew a data key without a version bump.

**2. A struct's value crosses mods on the generic backend** (`fbaea80b`). A data-only
host that names `guest.mods.call-struct` (`func(key: string, function: u64, args:
list<u8>) -> result<list<u8>, list<u8>>`, needing `call` and `serve`) carries a trait
value keyed `<mod>::<Struct>`. A call through the trait on another mod's struct
(`patina.data.call_struct.<t>.<m>`) keys the value (`TRAIT_KEY`), and sends the key, the
trait function's id, the value's fields (length first) and the call's arguments to
`call-struct`. The router's `route_struct` sends it to the struct's mod's `serve` (unit
`fnv("<key>#struct")`, a new `struct` line in `patina:calls`), or, for a function the
struct leaves to the trait's default, to the trait's mod's value default (unit
`fnv("<find>#value-default")`) with the value as its receiver. When the caller is the
trait's mod the host answers `NOT_SERVED` and the caller runs its own values-holder
default. P0984 (`StructDefaults`) now applies only to a host without `call-struct`. The
toy declares it; `conformance/mods/struct_values.pta` runs three mods on the
interpreter, wasmi and wasmtime. The net host still refuses
(`patina-net/tests/loads.rs`).

**3. Quantities and `text` in Rust bindings** (core `ab1583d9`; engine). The engine's
SDK has `quantity::{Time, Angle, Distance, Speed, Acceleration, Spin, Rate}`: each holds
a float in its kind's base unit, crosses as that float and is spelled by its kind. Its
named conversions (`from_millis`, `.degrees()` …) compute as the compiler computes the
unit's literal, so the bytes agree. `words::Text` is Patina's `text` on Manifold: the
engine's message (`LocalizedText`), crossing as its length and then the postcard
`text-bytes`. It is made with `Text::plain` or `Text::message`; its words are read only
from plain text. `cargo mod` bindings spell all eight instead of leaving the function
out. The interop proof's fourth test passes a quantity and a `text` both ways.
`patina-wire` gains `Error::HostValue`, and the value-encoding row says what `text` is.

**Calls made:**

- Struct units' offered traits are read from the struct's declaration
  (`StructSig::traits`); a struct's unit lists none in `offers`.
- `call-struct` is served through the existing `serve` export: no second export, and
  the router only picks the target.
- On Manifold, Patina's `text` is not UTF-8 words: it is the engine's message, so
  `Text` wraps `LocalizedText`, not `String`. The core's docs were wrong for a host
  that translates text, and they are corrected. Bytes that aren't a message are
  `HostValue`, a new error rather than a borrowed `Utf8`.
- The SDK modules are `quantity` and `words`, because `text` is the engine's
  text-shaping module. A quantity adds, subtracts and scales within its kind, and
  `Div<Self>` gives a bare `f64`. There is no arithmetic across kinds and no `From`.
- The interop's text checks go through Rust, since Patina can't compare text or put it
  into a string (P0328, P0903).
- The quantity macro avoids the words `base:` and `$base:`, which the layer guard
  reads as base keys.
- **Found, not fixed:** a trait is a value only where a struct the mod can see offers
  it. A `pub trait` whose mod has no struct offering it is a thing there, so a
  dependent's struct passed to it faults at run time instead of being refused. This is
  recorded on the status page with a plan.

**Commits:**

- Core (`exp/agnostic-core`, pushed): `fbaea80b`, `ab1583d9`; and this log.
- Manifold (`exp/agnostic-reach`, pushed): `fab4c5e` rebuild-base.sh, `bdd2e06` the pin,
  `b6bb381` the e2e and bench locks.
- Engine (`exp/agnostic-interop`, pushed): `28be1d22b7` the SDK and bindings, `7cbc9311a2`
  the pins, fixtures and interop proof, `68af672fde` the guard's words and mod_calls'
  count.
- Base (`exp/agnostic-base`, pushed): `5df2684` the code packs rebuilt.

**Verification:**

- Core workspace: 619 passed, 0 failed, 1 ignored (conformance included). clippy
  `-D warnings` on patina-link, -toy, -net, -host, -sema and -wire (`--all-targets`).
  `cargo fmt --check`, `split_tests --check` and `git diff --check` are clean.
- Manifold workspace (`--locked`): 2165 passed, 0 failed, 4 ignored. e2e with `--locked`:
  defaults 1, `horde_port` 10, crossmod 24, `base_traits` 2. clippy on `patina`.
- Engine:
  - the SDK, macros, mod-core, mod-types, cargo-mod, wasm-host-core, wasm-host and
    contract-describe: 1103 passed, 0 failed, 66 ignored;
  - interop 4 of 4;
  - server-state `mod_calls` 17 (1 ignored);
  - test-support (layer guards, source size) 88;
  - clippy native and wasm32 on the SDK and both test mods, and native on cargo-mod,
    mod-test and server-state;
  - `fmt-standalone`, `check-standalone-locks` (7 current), the docs-site lint (148
    pages) and `./dev sdk-canary`: all passed.
- The games: `manifold-dedicated` and `manifold-launcher` at `local-release`, and
  `patina` in Manifold. `play-patina.ps1 circuit -Check` and `horde -Check` each
  listened and ran 30 s with no script problem; horde logged one tick over budget in
  the console.

### Stage 41: a trait's kind is its declaration's (2026-12-09)

This fixes the defect stage 40 found, with the owner's approval of 2026-12-09. A trait was
treated as a value trait only where a struct the mod could see offered it. As a result:

- a `pub trait` that no struct in its own mod offered was read as a trait of things;
- a dependent's struct passed to it faulted at run time instead of being refused;
- two mods could read the same trait differently.

The work spans the core (`exp/agnostic-core`), Manifold (`exp/agnostic-reach`), the
engine (`exp/agnostic-interop`) and the base library (`exp/agnostic-base`).

**The kind is declared.** `value trait Shape { … }` declares a value trait. A plain
`trait` is a trait of things, the default. `value` is a core modifier word and is allowed
only on traits. The kind lives on the trait's signature (`TraitSig::kind`,
`TraitKind::{Thing, Value}`). The interface writes it as `pub value trait`, so every dependent, the Rust SDK and
the bindings read the trait's own answer. Nothing infers the kind from which structs
happen to be in sight.

The checker refuses each mismatch where it is written:

- **P0436 (new)** is raised at a struct's declaration that offers a trait of things,
  including a trait from a dependency or a foreign surface. Example message:
  "`Tile` can't offer `Shape`: it is a trait of things, which units offer, and a struct
  is a value". It carries the note "`shapes` declares `Shape` a trait of things; a struct
  offers only a `value trait`".
- **P0437** now covers both directions: a struct held where a trait of things is
  expected, and a thing held where a value trait is expected.

Units may offer value traits. They are then found with `world.all`, called as things, and
raise the trait's events. Values holders (`T#values`) and their defaults are emitted only
for value traits. Interface format version 4 carries the kind, and version 3 is refused
(P0239).

**Rust.**

- `#[pub_trait(value)]` declares a value trait. `PubTrait::VALUE` carries the kind into
  the engine's interface records (`TraitShape::value`, records version 5).
- `TraitValue<T>` and `#[pub_struct(offers = T)]` need `T::VALUE`, and `Thing<T>` needs
  `!T::VALUE`. Each is a compile-time assertion.
- `cargo mod`'s writer refuses a struct offering a trait of things, and a function that
  takes a trait of things as a `TraitValue`.
- The bindings choose `TraitValue` or `Thing` by the declared kind and emit `const
  VALUE`.
- The generic `guest.mods.call-struct` needed no change: it reaches only traits whose
  kind is now declared `value`.

**Calls made:**

- **The kind is declared, not inferred.** Inference can't express a library value trait
  with no struct of its own. Adding a struct shouldn't change other mods' signatures.
  This also replaces R9-1's data-held inference.
- **The default is a trait of things**, the common case and the old meaning of `trait`.
  `value` is a modifier word rather than a new keyword, so it costs no identifier.
- **A value trait may be offered by units as well as by structs.** Its slots then hold
  either a struct's value or a thing.
- **P0436 is raised at the struct**, the place the author can fix. The offer is still
  recorded, so later uses don't raise further errors.
- **P0437 covers both directions** rather than adding a second code.
- **The kind is part of the trait's db shape fingerprint, but not of its wire shape
  hash.** A trait changing kind already changes the interface version.
- **Interface version 4 and engine records version 5**, with no reader for the old
  formats (no compatibility before launch).
- **Rust refuses mismatches at compile time:** const assertions after monomorphization,
  plus the writer's refusals. A misuse fails `cargo build`, not a run.
- **The base library's `QuestTask` and `QuestReward` are now `value trait`s.** Only
  structs offer them. The base's released `.patina/interface.pta` (v0.5.0) is a release
  record and stays as released.

**Tests that fail without the fix:**

- core `patina-toy/tests/trait_kinds.rs` (8 tests: P0436, P0437 both ways, and a
  dependent's struct passed to a value trait its mod never offers);
- `interfaces.rs` (only version 4 is read, and another toolchain's struct may not
  offer a trait of things);
- conformance `mods/value_trait.pta`;
- the interop proof's new test,
  `value_traits_no_struct_of_their_mod_offers_cross_both_ways`:
  - Rust's `Rings` is offered by Patina's `Chime`, and `rung` is 90;
  - Patina's `Sounds` is offered by Rust's `Bell`, and `hear` is 70;
- `cargo mod` writer tests (an unoffered value trait, and each refusal);
- `receiver_test` (a `Thing` of a trait of things).

**Oracle** (the stage 40 CLI, `b6bb381`, against this one, both on stage 41 inputs): 149
of 262 cases differ, all explained.

- **141 cases differ only in component bytes, at the same size.** Each is the 32-byte
  hash of a dependency's interface (`deps/<pack>.pta`), which changes with the v4
  header. Checked byte by byte on conformance A1.
- **base-logic, conformance X3#base and example 09's base shrink** (52876 to 51372
  bytes, and so on). They check and lower fewer functions (16 to 13 in base-logic)
  because their traits (`Burnable`, `Freezable`, `Powered` and the like) are traits of
  things and no longer get a values holder.
- **base-quests, example 11-questbook and `mods/patina-proofs-e` now build.** The stage
  40 CLI refused `value trait` (P0101). Their mistakes `u1` and `u2` lose only those
  P0101 errors and keep their intended errors.

**Commits:**

- Core (`exp/agnostic-core`, pushed): `243df0fa`; and this log.
- Manifold (`exp/agnostic-reach`, pushed): `a08eb47` (the pin, the prelude's `value
  trait Motion`, tests and docs), `e7ed9e1` (the e2e and bench locks), `fc893be` (the
  sketchbook, so `examples/` is what it exports).
- Engine (`exp/agnostic-interop`, pushed): `931b54acf1` (the SDK, macros, cargo-mod,
  pins, fixtures, the interop proof and docs).
- Base (`exp/agnostic-base`, pushed): `9d8bf1a` (base-quests' value traits; the code
  packs rebuilt).

**Verification:**

- Core workspace: 628 passed, 0 failed, 1 ignored (conformance included). clippy
  `-D warnings` native on the touched crates; `cargo fmt --check`, `split_tests --check`
  and `git diff --check` are clean.
- Manifold workspace (`--locked`): 2165 passed, 0 failed, 4 ignored. The first run found
  that `examples/` had been edited by hand rather than exported from the sketchbook;
  `fc893be` changes the sketchbook, and `patina-corpus` passes again. e2e with `--locked`:
  defaults 1, `horde_port` 10, crossmod 24, `base_traits` 2. clippy `-D warnings` on
  `patina` and `patina-corpus`.
- Engine:
  - the SDK, macros, mod-core, mod-types, cargo-mod, wasm-host-core, wasm-host,
    contract-describe and test-support (layer guards, source size): 1222 passed, 0
    failed, 66 ignored;
  - interop 5 of 5;
  - server-state `mod_calls` 17 (1 ignored);
  - clippy `-D warnings` native and wasm32 on the SDK, macros and both test mods, and
    native on cargo-mod;
  - `fmt-standalone` and `check-standalone-locks`: clean. `./dev sdk-canary`:
    every step passed.
- The games: `manifold-dedicated` and `manifold-launcher` at `local-release`, and
  `patina` in Manifold. `play-patina.ps1 circuit -Check` and `horde -Check` each
  listened and ran 30 s with no script problem. Horde logged one tick over budget in
  the console, as in stage 40.
- Oracle: above. The release gates and browser tests weren't run in this migration.
