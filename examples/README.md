# The example corpus

Every piece of Patina written while designing the language, as files a parser, a
checker and a test runner can read. It is generated from the design sketchbook
(`design/sketchbook.html`) by `tools/export_corpus.js`; change the sketchbook and run the
export again rather than editing these files.

```
node tools/export_corpus.js
```

The suite holds this: `cargo test -p patina-corpus --test examples_generated` runs the
export into a folder of its own and fails on any generated file (`scripts/`, `decisions/`,
`INDEX.md`, `corpus.json`) that differs from the one here. It needs Node;
`PATINA_SKIP_NODE_TESTS=1` skips it and says so. The README, `assets.txt` and
`host-names.json` here are kept by hand.

## What's here

| Path | What it is | What a tool should do with it |
|---|---|---|
| `scripts/NN-name/*.pta` | The sketchbook's example scripts, complete files | Parse and check with no errors |
| `scripts/NN-name/*.ron`, `*.toml` | The data files those scripts work with (block definitions, brains, quest chapters, input actions, mod manifests) | Check against the scripts they name |
| `scripts/NN-name/mistakes/ID.*` | A script with one deliberate mistake (the sketchbook's "Make mistakes") | Report exactly one error, matching `ID.expect.json` |
| `scripts/NN-name/mistakes/ID.expect.json` | The expected error: `line`, the `token` it points at, the `message`, `help` and quick `fix` | Compare against the checker's first diagnostic |
| `scripts/NN-name/compare/*.pta` | An option a decision rejected, written out whole to compare with what the language does (03's `nowait.pta`, the countdown M2 turned down for `wait`) | Parse it; don't check it: it uses what the language doesn't have |
| `decisions/ID/NN-option.STATUS.EXT` | The code shown for one option of one design decision. `STATUS` is `decided`, `rejected` or `proposed` | See below |
| `INDEX.md` | Every script, file and expected error, for reading | — |
| `corpus.json` | The same, for tools: one entry per file with its kind, script, decision and status | Drive a test runner from it |

## Decision fragments

Fragments are not whole files. They are the snippets that explain each decision, so
they may contain `…` meaning "something omitted", several unrelated lines in a row, and
comments that describe an error rather than code that should produce one.

- **`decided`** fragments show syntax the language has. A parser in fragment mode
  (items, members or statements, with `…` accepted as a placeholder) should accept them.
  A fragment it can't parse points at grammar that is missing or ambiguous.
- **`rejected`** fragments show syntax the language chose *not* to have. They are kept as
  counter-examples; a parser is not expected to accept them, and accepting one is worth a
  second look.
- **`proposed`** fragments are still under discussion.

## Using the corpus to find gaps

1. **Parse everything.** Scripts and `decided` fragments that don't parse show what the
   grammar (`docs/grammar.md`) is missing.
2. **Check against a host description.** Every engine name the corpus uses
   (`world.block_at`, `entity.motion.start`, `holder.aim.trace`…) must come from the host
   or the base library. `node tools/host_inventory.js --host <host.json>` collects them
   and lists the ones Manifold's description (`host.json`) doesn't describe.
3. **Match the mistakes.** Each `mistakes/` file must produce its expected error, and
   only that one.
4. **Add probe scripts** for kinds of game the sketchbook hasn't covered. Whatever they
   need and the corpus doesn't have is a gap in the language or the host.
