# Agnostic core: where it stands (2026-12-07, after stage 16)

A short status page for the [agnostic-core proposal](2026-12-06-agnostic-core.md). The
proposal's stage log has the detail: every commit, test count and design call.

## Done

Patina is now a host-neutral language with three hosts. Stages 0 to 11 kept Manifold's
output byte-identical: the compatibility oracle compiled 261 Manifold sources after each
and found no difference. Stage 12, the oracle re-cut, changed Manifold's recorded output
on purpose (readable messages and host-neutral entry names), classified every
difference against its cause, and recorded a new baseline. The Bevy lane (Bevy 0.20,
several scripts an entity, another entity's scripts) was then rebased onto stage 12,
its cross-carrier paths put through stage 12's limits. Stage 14 gave generic hosts
waits on events, state carried across a changed script, and swapping a running mod's
code (Manifold's output unchanged: oracle zero-diff). Interop A1 published the value
encoding (`patina-wire`). Stage 15 gave interfaces their second format (marks as `@`
syntax, a header naming the producer, checks on another toolchain's interface,
`patina interface check`; `docs/reference/interfaces.md`) and moved the last game words
that had a plan. Its only change to Manifold's output is the hash a component keeps of
a dependency's interface text, now read with `@` marks; the code built is
byte-identical. Stage 16, the rename sweep, gave every core name that called a unit
`component` its own word and, as backward compatibility no longer keeps a word, made
the formats the core writes and reads say the core's words too (the reload shape's
format 3, `host.json`'s `rollback` and `types`, the built names), dropping the readers
of older formats. The code built is unchanged (every differing component compared as
text with the names mapped back), and the oracle's baseline is
`baseline-7f714520.json`.

| | Where | Proof |
|---|---|---|
| Core language | `patina-lang`, branch `exp/agnostic-core` | 537 tests, 0 failures; no route to Manifold (`cargo tree -i patina-manifold` is empty) |
| Toy host | `hosts/toy` (`patina` binary) | 31 programs and 17 deliberate mistakes in `conformance/core`, run on the interpreter, on wasmi and as a wasmtime component, with identical results |
| Bevy host | `Manifold-Game/patina-bevy`, branch `exp/agnostic-core`, pins core by rev (Bevy 0.20.1 on Rust 1.97) | 24 tests: scripts as components, several scripts per entity, another entity's scripts through a handle, Transform fields as properties, time, input, spawn/despawn, waits, a stopped runaway loop, a fired `signal` waking a wait, and swapped code keeping each entity's state |
| Manifold host | `Manifold-Game/patina-manifold`, branch `exp/agnostic-core`, pins core by rev | 2,113 tests, 0 failures; oracle zero-diff against the stage 16 baseline; `e2e/manifold` 545 passed, the 2 known `magpie` flakes |

How a host plugs in:
- **Data:** `host.json` with a `surface` section (its words, kinds, sides, triggers, types, marks), plus WIT and a prelude. A data-only host is complete.
- **`Dialect`** (optional): checker rules that are too semantic for data.
- **`HostBackend`:** lowering and linking. `GenericBackend` gives any data-only host
  canonical-ABI calls from WIT, an instance per handle, bounded memory, paused calls
  (`wait`, `wait first`, tasks) resumed by the host, events the host fires
  (`surface.events`, `guest.fire`) that handlers hear and waits wake on, and state
  carried by name into a new build, so a host swaps a running mod's code with save,
  new instance, load (`GenericLinked::carried_from` gives the notes to show).

`hosts/toy/README.md` is the guide to describing an engine to Patina, and patina-bevy's
README is the Bevy quick start. The Bevy host moved out of the core on 2026-12-07: it is
a starter that shows hosting Patina is easy, and full Bevy support is a community
venture built on it.

## Not done

- **Manifold words still named in the core.** The guard `crates/patina-syntax/tests/game_words.allow`
  counts them, and the count may only shrink. After stage 16 there are 3, from 923
  (24 after stage 15): the IR printer's `block` instruction and the language server's
  `items` field, twice. `old:component` is 0 (1,233 before the sweep). What the guard
  does not count: about thirty messages still say a Manifold word in prose (`sync`,
  "stays on the server"), waiting for the profile's nouns to fill them; and the
  interface v1 reader stays until the base library is rebuilt with v2.
- **Interfaces from other toolchains.** The format, its checks (P0233 to P0239) and
  `patina interface check` are ready; the engine's `cargo mod` writes v2 on the
  `exp/agnostic-interop` engine branch (interop stage C), whose `host.json` words
  stage 16 moved on `exp/agnostic-names`.
- **`e2e/manifold` ran again at stage 16** (engine `exp/agnostic-names`, Enki 936e588):
  545 passed and 2 known `magpie` flakes over 168 binaries, after a counter test's
  reload-shape line, three test callers' renamed core names and a setup fix (the Enki
  tests build the engine from outside the checkout, so the linked core's patch stays
  out of the engine's build). The release gates and browser tests weren't run. See the
  proposal's "Stage 16" and "e2e run (2026-12-07)".
- **Docs.** Stage 11 gave the core its own language reference and error catalogue,
  built on the toy host, with `docs/hosts.md`, the README and `llms.txt`; Manifold's
  reference keeps its own words and links the core's. Left: 98 core codes with no toy
  example (each says why), and Manifold's prose pages still repeat some of the core's
  rules inside sections that carry its own. `decisions.md` still lives in Manifold.
- **Generic hosts can't yet** (since stage 12 the checker refuses each where the script
  writes it, P0980 to P0989):
  - wait on an event of another carrier's unit (P0981; its own carrier's events and
    the host's wake a wait, and a `wait until` polls), or call a function that waits
    onto another carrier's unit (P0980);
  - draw `random` (P0982), keep conserved types (P0983), call into another mod (P0984),
    keep unique values in vars (P0985), run an `upgrade` (P0986), or keep a persisted
    var of a type the host doesn't name (P0987);
  - reach another carrier's unit without `guest.instances` (P0984), find every carrier
    of a unit without `guest.instances.all`, or find by distance (P0989);
  - carry a changed struct field by field, or an enum by its case names (a var whose
    type changed beyond `int` to `float` or `T` to `T?` starts again);
  - start or emit inside a call onto another carrier's script, or find things by a
    trait.

  The last two, and a narrowed handle kept across a wait, still reach the link (P0990):
  the first needs a mod-wide pass over the typed bodies, and no data-only host offers
  traits on carriers or declares a narrowed handle yet. The Bevy plugin doesn't watch
  its script files: a game compiles and calls `PatinaControl::swap`.

## Decisions taken under the owner's delegation

Each is recorded with its reason in the proposal:
- The parser recognises host words by shape, not spelling. `every` stays a core word.
- Who owns a word:
  - the core keywords, plus the future words `const`, `dyn`, `impl`, `macro`, `static` and
    `yield`, can't be claimed by a host;
  - the core takes a new keyword only in a new edition;
  - conflicting profile declarations are a load error.
- Conserved values (make, merge, split, burn) are core, not a host op.
- Each binary registers its host with `main_with`, rather than through dylib plug-ins.
- Bevy scripts compile at startup. Fuel, not epochs, stops a runaway handler. Instance
  state belongs to the host.
- What a generic host can't carry is a lack its backend fills from what `host.json`
  declares (`guest.instances` lets scripts reach another carrier, its `all` lets them
  find every carrier), never a rule for one host.
