# The Patina language reference

What Patina is today: every construct, type and rule of the language as the compiler
builds it, for any host. A host is the program that runs Patina code (an engine, a game,
a tool), and it adds words of its own: the kinds of thing a script declares, where code
runs, what a script may call. This reference covers the language those words sit in.
How a host adds them is [Writing a host](../hosts.md); the syntax alone is
[the grammar](../grammar.md).

| Page | Covers |
|---|---|
| [Lexical structure](lexical.md) | files, comments, names, the words of the language, literals, units, text, lines |
| [Types](types.md) | numbers, quantities, strings, optionals, lists, maps, ranges, structs, enums and traits as values, conversions |
| [Items](items.md) | units and their members, functions, structs, enums, traits, generic functions, type aliases, `extend`, constants |
| [Statements](statements.md) | locals, assignment, `if`, `match` and patterns, loops, `return`, `emit`, `defer` |
| [Expressions](expressions.md) | precedence, names, arithmetic, comparison, calls and labels, building values, closures |
| [Failure](failure.md) | `fails`, `fail`, `try`, `??`, matching a failure, and what a failure undoes |
| [Events and handlers](events.md) | `event`, `emit`, `on`, `on start`, timers, and when handlers run |
| [Waits and tasks](waits-and-tasks.md) | `wait`, `wait until`, `wait first`, `start` and `Task`, paused calls through saves |
| [Unique values](unique.md) | values that can't be copied, and conserved amounts |
| [Modules](modules.md) | a mod's files and namespace, `pub`, and building against another mod |
| [A host's words](host-words.md) | how the words a host declares appear in code: kinds, modifiers, sides, handler forms, the prelude |
| [Interfaces](interfaces.md) | patina-interface 4: the declarations a mod's dependents read, its header and marks, and what another toolchain may write |
| [Value encoding](value-encoding.md) | patina-wire 1: the bytes a value is across a call between mods or from a host, for any toolchain |
| [Signatures](signatures.md) | the hash a call between mods is checked by, and how a type is spelled for it |
| [Error codes](errors/README.md) | every core diagnostic, `P0100` to `P0991`, with an example that gives it and the fix |

## How to read it

- **Examples compile.** Every ```` ```patina ```` block on these pages is a whole script,
  built through every stage of the compiler, the link included, on the
  [toy host](../../hosts/toy/README.md) by `crates/patina-toy/tests/reference.rs`: a
  change to the compiler that breaks one fails the suite. A block marked `fails=P0712`
  is a mistake that gives that error first; `warns=P0890` builds, with that warning.
  A script is mod `game` unless its fence says otherwise.
- **The toy host's words.** The examples use the toy's words: `actor` declares a unit,
  `on tick` runs every tick, `saved` keeps a var in the host's store, `sole` marks a
  struct that can't be copied, and `print`, `clock.now()` and `store` are its calls
  ([hosts/toy](../../hosts/toy/README.md)). Another host has other words for the same
  mechanisms: Manifold writes `component`, `sync` and `unique`; the Bevy host writes
  `script` and `on update`. [A host's words](host-words.md) says how to read them.
- **What a unit is.** The core calls a host's declaration with members a **unit**: the
  toy's `actor`, Manifold's `component`, Bevy's `script`. Its code runs for a
  **carrier**, the thing the host runs it on (an entity), or once, on a host of
  singletons such as the toy.
- **Not built yet** marks what is decided and not in this compiler, so nothing on a page
  is a promise the compiler doesn't keep. What a host's backend runs is the host's: the
  generic backend that data-only hosts use can't carry a few things, which the checker
  refuses where they are written (P0980 to P0989), and each page says which.

To check the reference after a change:

```text
cargo test -p patina-toy --test reference
PATINA_REFERENCE=types cargo test -p patina-toy --test reference     # one page
PATINA_REGEN_REFERENCE=1 cargo test -p patina-toy --test reference   # rewrite the error index
```

Manifold's own words (blocks, items, prediction, screens, data files) are in
[Manifold's reference](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/docs/reference/README.md),
which links back here for the language.
