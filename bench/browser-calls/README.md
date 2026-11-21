# The call bench: a call between two Patina mods, native and in the browser

What one call into another mod's function costs (criterion 4 of
[the 1.0 checklist](../../docs/patina-1.0.md)), for the same Patina code on both
hosts. The results are in [performance.md](../../docs/performance.md), "Calls between
mods".

## The mods

`patina-callee` offers two functions, two ways. `add(n)` stores a var, and `read()`
answers 1: [slice 8's](../../docs/slice-8-costs.md) "the callee stores a var" and
"the callee only answers".

- **Direct**, on another entity's component: the callee gives each player who joins a
  `Tally`, a component on the player's body with the two functions. Each caller keeps
  the player who joined and calls `p.Tally.add(i)` through them.
- **Through a trait**: the callee's world component `Ledger` offers the two functions
  as the `pub trait Tallying`. Each caller finds it with `world.all(Tallying)` and calls
  `t.add(i)`. This way needs no player.

Six caller mods each have one world component whose timer, every second, runs a loop
of 2,000 turns:

| | Direct | Through the trait |
|---|---|---|
| calls `add` each turn | `patina-calls-store` | `patina-calls-trait-store` |
| calls `read` each turn | `patina-calls-answer` | `patina-calls-trait-answer` |
| calls nothing | `patina-calls-none` | `patina-calls-trait-none` |

Each caller is a mod of its own because the cost ledger has one timer row per mod.
The callee's fuel and time count toward its caller's run. So one call costs (a run of
the loop with calls − a run of the same way's `none`) / 2,000. The direct call goes
onto another entity: a callee on the caller's own entity would take the slower path
that copies the caller's state out and back. Every reading is the ledger's own: the
mean of the runs in its 600-tick window. There are three readings a window apart, and
the median of the three is reported. Each caller prints once, on its fifth run, what
its loop added up to (`bench: 2001000`, or `bench: 0` where it found nothing to call),
and both runners fail if a loop they need found nothing.

**In browser singleplayer the direct way doesn't run.** The page's server never tells
the baked server mods of the local player's join: no `player_joined` handler runs (the
callee gives no tally and the callers keep no player; no script problem is reported).
So the browser measures the trait way, and reports the direct way as not run until
the engine delivers the join there.

## Running it

Natively, `e2e/manifold/tests/call_costs.rs`, a release gate that only prints:

```
e2e/manifold/release-gates.sh call_costs
```

In the browser, the page runs a server of its own in a worker (browser singleplayer).
That server runs only modules baked into the page, so the bench needs a page of its
own: canary-web, the engine's test game, with these mods baked beside it.

```
e2e/browser/build-bundle.sh                         # the web tree, once per engine commit
bench/browser-calls/build-web.sh                    # the bench's page, in that tree
taskset -c 0-3 node bench/browser-calls/calls.mjs target/web-engine
bench/browser-calls/build-web.sh --restore          # the no-game page the browser tests need
```

`build-web.sh` builds the mods with this checkout's compiler. It copies `web/` (the
game crate) beside canary-web in the tree, an export of the engine (the engine's
checkout is never written), and runs the engine's `e2e/build.sh` there. `calls.mjs`
boots singleplayer in headless Chromium and reads the server's ledger with
`/scripts cost`, as a player reads it. Pin it and hold the machine alone, as with
every timed run.
