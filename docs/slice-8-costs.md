# Slice 8, the follow-up: what a trait costs

Rung 8 ([slice-8-report.md](slice-8-report.md)) built trait objects across mods and
measured them. Two of its numbers were the owner's to fix before rung 9: the time of a
call across mods, and the code a mod carries for using traits. With them came the notice
for mods built against different versions of a trait. The engine's half is
`specs/trait-calls.md` in the engine's review folder (the notice, one find, a cheaper
call path); this is the compiler's.

Branch `follow/rung-8-costs`, cut from `main` at `33b0774`. Engine `5936417bc` (`claude/patina-slice`: the notice, the find, and its path work). Built
and tested on the laptop only.

## 1. Before and after

Fuel is the engine's count of guest instructions. Times are with the test binary pinned
to four full cores, the engine at `dev` and at release. Bytes are of a shipped component
(one without its names) unless a row says otherwise. "Before" is `main` at `33b0774`,
measured by this branch's first commit (`40c950b`, which changes only tests) on engine
`6dad5ac3d`.

| What | Before | After |
|---|---|---|
| **A call across mods, the callee stores a var: in all** | 2,067 fuel; 33.25 µs at `dev`, 2.71 µs at release | **1,520 fuel; 33.29 µs at `dev`, 2.35 µs at release** |
| of which the offerer's side | 1,186 fuel | 732 fuel |
| of which the caller's own side | 881 fuel | 788 fuel |
| A call across mods, the callee only answers | 2,035 fuel; 29.76 µs, 2.02 µs | 1,113 fuel; 25.30 µs, 1.57 µs |
| A call onto another entity's component in the mod: stores | 2,157 fuel; 14.83 µs at `dev`, 1.21 µs at release | 643 fuel; 10.11 µs at `dev`, 0.82 µs at release |
| The same: only reads | 2,119 fuel; 12.10 µs, 0.92 µs | 409 fuel; 7.47 µs at `dev`, 0.48 µs at release |
| The same: an empty function (the glue alone) | 2,113 fuel; 12.19 µs, 0.84 µs | 178 fuel; 3.68 µs at `dev`, 0.19 µs at release |
| The same store, the caller holding three writable parts | 2,960 fuel; 21.42 µs, 1.58 µs | 643 fuel; 9.70 µs at `dev`, 0.75 µs at release |
| The callee calls back onto the caller's entity | 4,753 fuel; 24.40 µs, 1.90 µs | 1,829 fuel; 17.30 µs at `dev`, 1.31 µs at release |
| Through the trait to the mod's own thing: stores | 2,169 fuel; 14.61 µs, 1.15 µs | 658 fuel; 9.74 µs at `dev`, 0.77 µs at release |
| Through the trait to the mod's own thing: reads | 2,141 fuel; 12.20 µs, 0.94 µs | 430 fuel; 7.46 µs at `dev`, 0.47 µs at release |
| A call on the handler's own component | 35 fuel | 29 fuel; under 0.05 µs at `dev`, under 0.05 µs at release |
| One turn of a loop over what a query found, no call | 238 fuel over a component, 326 through a trait | 48 and 52 fuel |
| The same call in a mod with 18 more components | grew with the mod (1,834 fuel at 6 handlers, 2,157 at 12) | 643 fuel against 643 |
| One cast's region queries, K offering types | K | 1 |
| The caller's first trait call | 4,762 bytes | 2,391 bytes |
| A second trait function called | 232 bytes | 199 bytes |
| An offerer's first offering component (two functions) | 2,889 bytes | 2,432 bytes |
| A second offering component | 1,084 bytes | 635 bytes |
| `patina-nova`, shipped (with names) | 36,838 bytes (46,247) | 30,550 bytes (39,850) |
| `patina-belt`, shipped (with names) | 25,437 bytes (32,825) | 22,392 bytes (29,858) |
| The nova's words | 3,271 bytes | 1,491 bytes |
| The grapple, which uses no trait (with names) | 27,988 bytes, its core 16,075 | 26,082 bytes, its core 14,169 |

## 2. What changed, by what it bought

**The wasm backend stopped passing every value through a local.** It set a local for
each intermediate value and read it straight back: two instructions and four bytes
each, about a fifth of every function. A value set once and read once by the very next
instruction now stays on the stack, and locals of one type are declared as a run. Every
mod's code is about 18% smaller and every call's fuel with it. The compiler's own tests
run the IR in an interpreter and cannot see what the backend emits: the first version
dropped a held value when the next instruction's value was held too, the interpreter
tests passed, and the end-to-end suite failed at once. `patina-wasm/tests/held_values.rs`
now pins the emitted instructions for each case.

**A call's fuel no longer grows with the mod.** Every call onto another entity's
component zeroed a frame table sized for every component of the mod, in a loop: 42% of
the call's steps in a mod of 21 components. It is one `memory.fill`. The cost test holds
the same call in a mod with 18 more components to within 5%.

**A function says what it touches** (`patina_sema::access`): the vars it reads and
writes, the components whose settings it reads, and whether its code can reach beyond
its own entity, closed over what it calls. Anything not modelled exactly (a wait,
amounts, an upgrade) is "everything". Where a component is entered from outside its own
run, the backend goes by it:

- only the parts the function reads are read from the host, and only the parts it may
  change are compared and written back; a function that changes nothing writes nothing;
- an offered function declares those parts to the engine, not every part of the mod;
- **the caller's own frames are left alone when the callee cannot see them.** They went
  to the host before every such call and were read again after, for a call chain that
  comes back to the caller's entity. A callee whose code stays on its own entity cannot
  come back, unless that entity is the caller's: each callee has a guard the call site
  asks. The chain that does come back (the duel probe, BK9) keeps the old path, and
  costs less only because everything else does.

**One find.** A query asks the engine once (`entity.offering`), by a trait's key and
shape or by component types. The engine's rows are things as a list holds them, so its
answer is the list: the two searches, the merge and the question of who offers are gone
from every mod, and a cast is one region query whatever the number of offering types
(it was one each, against 64 a tick).

**Traits in the declarations.** Each mod says what it has to do with every trait other
mods can name (section 3). That is now what "offers this trait in this shape" means and
what the host's notice compares; the hidden `#is` and `#any` offers of rung 8, their
functions, their arms and their text are gone.

**Words.** A refusal was one sentence for every host function and every way it could
refuse. What was refused is now one text a call, how is one text a reason shared across
the mod, and a reason this compiler has no words for is the engine's name for it put
into one sentence. They are joined when a run fails.

**`patina build --ship`** leaves out the two names sections: a fifth of a mod. A problem
still has its file and line (`manifold.debug` stays), proved end to end on the native
host for a trap and for a run out of fuel.

**Smaller things.** The calls export leaves at the arm that matches (it tested every
function the mod has on every call). A part's bytes, an entity's lasting id and a call's
reply are written to one fixed place, not a new allocation each. A function that gives
nothing back allocates nothing for it.

## 3. What two mods must agree on, now

This replaces the `#is` and `#any` rows of the rung-8 report's section 3; the rest of
that section (a method's id, a component's type id, a type's spelling, the bytes of a
call) stands. `id(s)` is the engine's type id of a string, 64-bit FNV-1a over its bytes.

| What | Value |
|---|---|
| A trait's key | `<trait's mod>::<Trait>`, as `base::Freezable`; the mod's id is as its dependents list it under `[deps]` |
| A trait's id, where a search names it | `id(<key>)` |
| A trait's shape | `id(<shape string>)`, the string as the rung-8 report spells it: for the example `id("fn freeze(time)->nothing;fn is_frozen()->bool;event thawed;")` |
| A thing in a list, and a row of `entity.offering` | the entity's session handle, its lasting id, the offering component's type id: three `u64`, little-endian, 24 bytes |

**What a mod declares** (`ModDeclarations.traits`, format 15), one entry each, every
entry with the trait's key and the id of the shape the mod was built against:

- `Declares`, for each `pub` trait the mod itself defines;
- `Offers { component }`, for each component that offers a trait other mods can name,
  with the component's type id;
- `Uses`, for each such trait the mod asks the world for or calls through.

Beside them, as before: for each offering component and each function of the trait, an
offer `(component type, method id) -> its function`. Nothing hidden is offered.

**What a mod asks:** `entity.offering(trait-shape((id(<key>), <shape id>)), …)` for a
trait other mods can name; `components([…])` with its own offering components for one
only it can name, and with one type for a query by a component.

A mod written against the SDK that declares the same (`declare_traits!`) and reads and
writes the same bytes is found and called by a Patina mod, and the reverse. Two mods
whose shapes differ do not find each other, and the host says so once, by name, to the
creator of the one to rebuild.

## 4. The budgets

Set by the orchestrator from stage 0's measurements, each held with a tenth of slack.
Fuel and bytes gate; times are reported at both profiles and gate at release only.

| Gate | Budget | Now |
|---|---|---|
| A call onto another entity's component that stores | 900 fuel | 643 fuel |
| The same, the callee reads, or does nothing | 750 fuel | 409 fuel |
| The same store from a caller with three writable parts | 900 fuel | 643 fuel |
| Through the trait to the mod's own thing: stores | 920 fuel | 658 fuel |
| Through the trait to the mod's own thing: reads | 770 fuel | 430 fuel |
| A call's fuel does not depend on the size of the mod | within 5% with 18 more components | 643 against 643 |
| The callee calls back onto the caller's entity (must not rise) | 4,753 fuel | 1,829 fuel |
| A call on the handler's own component | 35 fuel | 29 fuel |
| Across mods, the offerer's side, stores | 700 fuel | 732 fuel (over by 5%, inside the slack) |
| Across mods, the caller's own side | 800 fuel | 788 fuel |
| Across mods, in all | 1,500 fuel | 1,520 fuel (over by 1%, inside the slack) |
| Across mods, Patina to Patina, at release | 3 µs | 2.35 µs |
| A shipped build's names | 0 bytes | 0 bytes |
| The nova's words | 1,400 bytes | 1,491 bytes (over by 6%, inside the slack) |
| The caller's first trait call | 2,300 bytes | 2,391 bytes (over by 4%, inside the slack) |
| A second trait function called | 250 bytes | 199 bytes |
| An offerer of the mod's own in a switch | 40 bytes | 26 and 28 bytes |
| A first offering component | 2,300 bytes | 2,432 bytes (over by 6%, inside the slack) |
| A second offering component | 600 bytes | 635 bytes (over by 6%, inside the slack) |
| `patina-nova`, whole | 33,500 bytes | 30,550 bytes |
| `patina-belt`, whole | 24,500 bytes | 22,392 bytes |
| A mod with no trait | no larger than on `main` | 26,082 bytes against 27,988 |
| One cast's region queries | 1 | 1 |
| The whole end-to-end suite with what each offered function declares it touches | all pass | all pass |

Where they are asserted: bytes in `crates/patina-db/tests/freeze_backend.rs`
(`what_a_mods_bytes_are`, the caller's cost test) and `grapple.rs`; names in
`crates/patina/tests/freeze_driver.rs`; fuel and the release time in
`e2e/manifold/tests/freeze.rs` (`the_cost_of_a_call_across_mods`, which says the profile
it ran at).

**Over a budget, inside its slack** (none is off by the fifth that was to come back as
a number, and none was moved):

- *The offerer's side of a call across mods*, 732 fuel against 700, and with it the call
  in all, 1,520 against 1,500. What is left on the offerer's side is the call arriving
  (the canonical ABI's two allocations, the export's arm), the entity's lasting id asked
  for on every call, one part read, and one part encoded, compared and written. The
  lasting id is the piece that could still go, with the engine's help (section 5).
- *The bytes of a caller's first trait call* (2,391 against 2,300) and of *an offerer's
  first component* (2,432 against 2,300). About 930 and 1,430 of them are the
  interfaces' types at the component's level, which `wit-component` writes once a mod.
  The code itself is 956 and about 410.
- *A second offering component*, 635 against 600: its two entries, its own write-back,
  and 244 bytes of declarations.
- *The nova's words*, 1,491 against 1,400: the test mod has three keys, each a name its
  handler listens for.

**The time.** A call across mods, a Patina mod's function that stores one var called
from another Patina mod, is 2.35 µs at release against the 3 µs gate (2.71 before; 33 µs
at `dev`, where the host is unoptimised and nothing here could move it). 1.04 µs of it
is inside the offerer's function as the host times it. The engine's own figure for the
crossing alone is about 1.1 µs. A call onto another entity's component inside a mod,
which rung 9's towers make on a timer, is 0.82 µs from 1.21, and 0.48 µs when the callee
only reads.

## 5. Not done, and why

- **One call for many things** (the engine's `call-each`): not built on either side, by
  the orchestrator's decision once the engine measured a call at release. The caller is
  not shaped for it.
- **The offerer still asks for its entity's lasting id on every call** (`ref-of`). Nearly
  every function uses the id, if only to name the entity when arithmetic overflows, so
  leaving it out needs the id handed to the call, which the engine declined for now.
- **The caller still reads its own frames again after a call across mods.** The callee
  could have come back into a spare instance of the caller's mod. The engine's re-entry
  bit, declined for now, would remove it.
- **A handler's own run still loads every part of what it reaches**, once a run: the
  summaries are used where a component is entered from outside. Doing the same for a
  dispatch touches every mod's code and was left for the rung that needs it.
- **The entity is asked for twice** when a handler's `by: Entity with X` is then called
  on: once by the handler's check, once by the call.
- **A frame cache for the whole run**, **words out of the module altogether** (a failure
  by a site's number, read from `manifold.debug`), and **writing the component without
  `wit-component`** (its wrapping is 18% of a mod): each is the next lever where these
  are not enough.

## 6. Found on the way

1. **The slice-8 report counted a call across mods twice.** The engine adds an offerer's
   fuel to its caller's row. A call across mods was 2,067 fuel in all, not 2,008 and
   1,186 beside it. The report's table is corrected.
2. **A call's fuel grew with the number of components in the mod** (section 2).
3. **Nothing in the compiler's tests runs the wasm it emits.** The interpreter runs the
   IR. A backend mistake is caught only by the engine end-to-end suite, which needs the
   lease and minutes; the emitter's own instruction-level tests are the first line now.
4. A third of an offerer's bytes was declarations, each function listing every part of
   the mod twice.

## 7. Commits and verification

`follow/rung-8-costs` (local; on the laptop as `lane/rung-8-costs`), on `main`'s
`33b0774`:

- `40c950b` costs (0): measurements before anything is changed
- `4ce1dbd` costs (4): a frame is zeroed in one instruction
- `c45e836` costs (3, 4): a summary per function, and frames that follow it
- `6a0ba1d` costs: the steps test subtracts by function across the two handlers
- `7af71bf` costs (4): a load made for what an entry touches, and none of it in a mod without one
- `2264177` costs (5): the calls export leaves at the arm that matches
- `90c86da` costs (4): a part's read answers into one fixed place
- `75ce71f` costs (3, 4): tests of what a call reads and writes
- `4c6b5cb` costs (4): an offered function declares the parts it reads and writes
- `efc3e69` costs (1): `patina build --ship` writes a component without its names
- `424ce1a` costs: a value read once, at once, stays on the stack; locals declared in runs
- `569818f` costs: a held value may hold another; the emitter's instructions are pinned
- `eb29485` costs (2): a refusal's words are joined from shared pieces
- `dd114ab` costs (2): a reason by the engine's name for it, from one sentence
- `6b67e63` costs (6, 8): the engine's one find, and traits in the declarations
- `91e03b7` costs (5): one fixed place for an answer taken at once; nothing returned costs nothing
- `d79eed2` costs (1, 9): a shipped build fails with its lines; the cost test holds the budgets
- `57add17` costs (9): the byte budgets are asserted
- `6514b10` docs: the architecture and the e2e README, for the follow-up to rung 8
- `abd69ef` docs: the slice-8 report's double count corrected, and where its numbers went
- `65c5448` costs (4): a component's write-back is its own function where runs say what they touch

and the commit with this report.

Verified on the laptop, under the lease: at `65c5448` (every change to code) the engine
end-to-end suite, 56 passed and none failed in its 12 test binaries (the 55 of rung 8 and
the shipped build's test), against engine `5936417bc`; the cost test again at release,
holding the lease alone, with every gate held. After the report's commit, the quick run (`patina-verify … quick`): formatting clean, the
compiler's tests 528 passed and none failed (518 on `main`), the ladder holds at
15 / 11 / 17 / 10. Clippy with warnings denied
is clean over the workspace. Nothing was pushed to `origin`; the engine checkout was
never written to.
