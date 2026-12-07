# Agnostic core: where it stands (2026-12-07)

A short status page for the [agnostic-core proposal](2026-12-06-agnostic-core.md). The
proposal's stage log has the detail: every commit, test count and design call.

## Done

Patina is now a host-neutral language with three hosts. Every stage kept Manifold's
output byte-identical. The compatibility oracle compiled 261 Manifold sources after each
stage and found no difference: same diagnostics, same output bytes.

| | Where | Proof |
|---|---|---|
| Core language | `patina-lang`, branch `exp/agnostic-core` | 0 test failures; no route to Manifold (`cargo tree -i patina-manifold` is empty) |
| Toy host | `hosts/toy` (`patina` binary) | 26 programs and 10 deliberate mistakes in `conformance/core`, run on the interpreter, on wasmi and as a wasmtime component, with identical results |
| Bevy host | `hosts/bevy` (own workspace, Bevy 0.20.1 on Rust 1.97, branch `exp/agnostic-bevy`) | 22 tests: scripts as components, several scripts per entity, another entity's scripts through a handle, Transform fields as properties, time, input, spawn/despawn, waits, and a stopped runaway loop |
| Manifold host | `Manifold-Game/patina-manifold`, branch `exp/agnostic-core`, pins core by rev | 2,117 tests, 0 failures; oracle zero-diff |

How a host plugs in:
- **Data:** `host.json` with a `surface` section (its words, kinds, sides, triggers, types, marks), plus WIT and a prelude. A data-only host is complete.
- **`Dialect`** (optional): checker rules that are too semantic for data.
- **`HostBackend`:** lowering and linking. `GenericBackend` gives any data-only host
  canonical-ABI calls from WIT, an instance per handle, bounded memory and paused calls
  (`wait`, `wait first`, tasks) resumed by the host.

`hosts/toy/README.md` is the guide to describing an engine to Patina, and
`hosts/bevy/README.md` is the Bevy quick start.

## Not done

- **Manifold words still named in the core.** The guard `crates/patina-syntax/tests/game_words.allow`
  counts them, and the count may only shrink. Sema has 570, each with a written reason, then
  db 132, ir 84, lsp 83 and the rest small. The largest groups are the found-block nodes and
  `ScriptCall` (core features build them), the editor rules, and the side and audience words.
- **`e2e/manifold` ran on 2026-12-07** (engine 71884f387, Enki 936e588): 544 passed, 3
  failed, 42 ignored over 168 binaries. The three are `magpie` tests that time out at
  1,200 ticks; they flake on the pre-split compiler too, with identical mod builds. Getting
  it to build took a re-resolved lock and three test callers moved to the split's API
  (Manifold 122e1b2). The release gates and browser tests weren't run. See the
  proposal's "e2e run (2026-12-07)".
- **Docs.** Stage 11 gave the core its own language reference and error catalogue,
  built on the toy host, with `docs/hosts.md`, the README and `llms.txt`; Manifold's
  reference keeps its own words and links the core's. Left: 94 core codes with no toy
  example (each says why), core messages that still say "component" on the toy, and
  Manifold's prose pages still repeat some of the core's rules inside sections that
  carry its own. `decisions.md` still lives in Manifold.
- **Generic hosts can't yet:**
  - wait on events, changes or signals, which are each host's own;
  - show a readable error for a link refusal (it still shows P0990 "compiler bug");
  - migrate vars when a script changes (state resets);
  - hot reload;
  - wait, start or emit inside a call onto another entity's script, or find by
    distance.
- **The two internal entry names** `patina.map.find_player` and `patina.task.player_again`
  keep Manifold words. Renaming them changes built modules, so it waits for a new oracle
  baseline.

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
