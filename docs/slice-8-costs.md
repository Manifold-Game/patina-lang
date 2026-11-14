# Slice 8, the follow-up: what a trait costs

Rung 8 ([slice-8-report.md](slice-8-report.md)) built trait objects across mods and
measured them. Two of its numbers were the owner's to fix before rung 9: the time of a
call across mods, and the code a mod carries for using traits. With them came the notice
for mods built against different versions of a trait. The engine's half is
`specs/trait-calls.md` in the engine's review folder (the notice, one find, a cheaper
call path); this is the compiler's.

Branch `follow/rung-8-costs`, cut from `main` at `33b0774`. Engine ENGINE_HEAD. Built
and tested on the laptop only.

## 1. Before and after

Fuel is the engine's count of guest instructions. Times are with the test binary pinned
to four full cores, the engine at `dev` and at release. Bytes are of a shipped component
(one without its names) unless a row says otherwise. "Before" is `main` at `33b0774`
measured by this branch's first commit, against the same budgets' test.

MEASURED_TABLE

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

GATES_TABLE

Where they are asserted: bytes in `crates/patina-db/tests/freeze_backend.rs`
(`what_a_mods_bytes_are`, the caller's cost test) and `grapple.rs`; names in
`crates/patina/tests/freeze_driver.rs`; fuel and the release time in
`e2e/manifold/tests/freeze.rs` (`the_cost_of_a_call_across_mods`, which says the profile
it ran at).

OVER_BUDGET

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

COMMITS
