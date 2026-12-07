# Agnostic core: where it stands (2026-12-07, after stage 15)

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
byte-identical, and the oracle's baseline is `baseline-ad91db50.json`.

| | Where | Proof |
|---|---|---|
| Core language | `patina-lang`, branch `exp/agnostic-core` | 537 tests, 0 failures; no route to Manifold (`cargo tree -i patina-manifold` is empty) |
| Toy host | `hosts/toy` (`patina` binary) | 31 programs and 17 deliberate mistakes in `conformance/core`, run on the interpreter, on wasmi and as a wasmtime component, with identical results |
| Bevy host | `Manifold-Game/patina-bevy`, branch `exp/agnostic-core`, pins core by rev (Bevy 0.20.1 on Rust 1.97) | 24 tests: scripts as components, several scripts per entity, another entity's scripts through a handle, Transform fields as properties, time, input, spawn/despawn, waits, a stopped runaway loop, a fired `signal` waking a wait, and swapped code keeping each entity's state |
| Manifold host | `Manifold-Game/patina-manifold`, branch `exp/agnostic-core`, pins core by rev | 2,118 tests, 0 failures; oracle zero-diff against the stage 15 baseline |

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
  counts them, and the count may only shrink. After stage 15 there are 24, from 923
  (82 after stage 13): ir 11, db 5, link 3, lsp 3, sema 1, host 1. Each is the core's
  own sense of the word (`block` as code, the language server's `items`) or a saved
  format (`amount`, `sync`, `server`, `predicted`, the frame layout's `component`), with
  its reason in the guard; `items` as the count word of a split message goes when the
  profile names a unique handle's units. `editor` is core vocabulary, the core's side
  role. Apart from these, 1,233 internal names still say `component` for a unit
  (`old:component`); a rename sweep is next.
- **Interfaces from other toolchains.** The format, its checks (P0233 to P0239) and
  `patina interface check` are ready; no Rust toolchain writes v2 yet (the SDK's
  `cargo mod` is its stage).
- **`e2e/manifold` ran on 2026-12-07** (engine 71884f387, Enki 936e588): 544 passed, 3
  failed, 42 ignored over 168 binaries. The three are `magpie` tests that time out at
  1,200 ticks; they flake on the pre-split compiler too, with identical mod builds. Getting
  it to build took a re-resolved lock and three test callers moved to the split's API
  (Manifold 122e1b2). The release gates and browser tests weren't run. See the
  proposal's "e2e run (2026-12-07)".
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
