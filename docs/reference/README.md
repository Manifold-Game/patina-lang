# The Patina language reference

What Patina is today: every construct, type and rule as the compiler builds it, without
the history of how it was decided. The design record, with the reasons and the options
turned down, is [decisions.md](../decisions.md); the syntax alone is
[grammar.md](../grammar.md); what a script meets at the compiler's and the engine's limits
is [limits.md](../limits.md).

| Page | Covers |
|---|---|
| [Lexical structure](lexical.md) | files, comments, names, the words of the language, literals, units, text, assets, lines |
| [Types](types.md) | numbers, quantities, time, text and strings, optionals, lists, maps, ranges, structs, enums and traits as values, entities, assets, conversions |
| [Items](items.md) | components and their members, functions, structs, enums, traits, amounts, data kinds, `extend` |
| [Statements](statements.md) | locals, assignment, `if`, `match` and patterns, loops, `return`, `fail`, `emit`, `defer` |
| [Expressions](expressions.md) | precedence, names, arithmetic, comparison, calls and labels, building values, closures, randomness |
| [Waits and tasks](waits-and-tasks.md) | `wait`, `wait first`, where a wait may stand, `start` and `Task`, paused calls through edits, `on load` |
| [Events and handlers](events.md) | `event`, `emit`, `on`, the engine's events, timers, requests, input, predicted and client code |
| [Components and data](components-and-data.md) | components and scopes, settings, sync, traits, blocks, unique values, data files, screens, saved state, creatures |
| [Editor code](editor.md) | brushes, strokes, cell brushes, gizmos |
| [Mods and dependencies](mods.md) | the namespace, dependencies, what crosses between mods, permissions, versions |
| [Error codes](errors/README.md) | every diagnostic, `P0100` to `P0991`, with an example that gives it and the fix |
| [Changes to the language](change.md) | what a newer compiler may change, and what it keeps (a draft) |

## How to read it

- **Examples compile.** Every ```` ```patina ```` block on these pages is a whole script,
  built through every stage of the compiler, against Manifold's host, by
  `crates/patina-db/tests/reference.rs`: a change to the compiler that breaks one fails the
  suite. A block marked `fails=P0712` is a mistake that gives that error; the pages of the
  error catalogue are made of such pairs. A script names assets from the example catalog
  (`examples/assets.txt`) and is mod `game` unless its fence says otherwise.
- **Not built yet** marks what is decided and not in this compiler, so nothing in a page
  is a promise the compiler doesn't keep.
- **The host.** Everything a script asks of Manifold (its types, functions and events,
  with their documentation) is in the host's prelude,
  [`crates/patina-manifold/prelude/manifold.pta`](../../crates/patina-manifold/prelude/manifold.pta).
  These pages use the host's names in examples without describing each one.

## Status

The reference describes patina-lang batch T (2026-11-22), against Manifold's host as the
engine's slice gives it (bulk-19, `7dd998da91`). Batch T adds data files' text keyed for
translation (the compiler's half, behind the engine's features) to batch S, which added
item behaviour (`item Name { }`, a stack's vars, item runs, tasks and predicted handlers,
traits on items, `me.Wand` in client code) and an upgrade across parts and for enums to
batch R, which added the ladder on base (its examples' stand-ins replaced by the base
library's code) to batch Q2, which added a kept kind's trait values decoded once a
revision, tags read like a list (`entity.tags.contains`, `add`, `remove`) and a client
`Cue` to stop, and `internal fn` refused by the engine too, to batch P. Batch P added the
formatter's R1 and R2, versioning-1's renames that keep saved state (`was` on a struct and
a quest task, an enum case renamed), base-lib-4's compiler halves (a setting typed by a
dependency's component, `on realm.<event>` from a dependency, a dependency's `extend`
functions, predictable marks, a dependency's data kinds, `world.create_team`, what a body
crafted, placed and broke) and `internal fn`'s compiler half, to batch O's measured
compiler stack on batch N. Batch N ran crossmod-1's engine-backed halves (`if mod`,
contract mods, `entity.Trait?`, a trait's event across mods) on batch M, which added
screens-text-1's block screens and text for each reader, and criterion 4's cost items, to
batch L, which merged criterion 7's language notes (late wakes, a failed resume, a
divergence's effect order), crossmod-1's mods working together (contract and glue mods, `if
mod`, `deprecated`, failing and waiting calls between mods, lists and maps across a call),
blocks-e6's per-state looks, light and loot, and client-team's input reads, client code's
presses, HUD values and team changes. Every example on these pages builds as its fence
says: 799 examples, among them 339 mistakes that each give their code first and 7 that give
their warning.

Error codes with no example (a mistake no single build can show, or a compiler bug): P0100,
P0490, P0606, P0801, P0802, P0803, P0823, P0905, P0974, P0975, P0990 and P0991; each entry
says why.

To check the reference after a change:

```text
cargo test -p patina-db --test reference
PATINA_REFERENCE=errors/p03.md cargo test -p patina-db --test reference   # one page
PATINA_REGEN_REFERENCE=1 cargo test -p patina-db --test reference         # rewrite the error index
```
