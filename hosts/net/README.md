# The net host: the core's second test host

The [toy host](../toy/README.md) is a host of singletons on one machine: one copy of each
actor, one side, a store, a ledger, random numbers and `print`. The net host is the other
half. It **declares what the toy doesn't** and **lacks what the toy has**, so that
between the two every rule of the core that a data-only host can meet has an example that
builds on a real host. The error catalogue's examples name it in their fence
(` ```patina host=net `), and the reference test builds them here.

Like the toy, it is data alone, read by the generic backend:

| File | What it is |
|---|---|
| [`wit/net.wit`](wit/net.wit) | `net:host@0.1.0`: the log, the clock, a node's glow, batches, and the guest world's imports and exports |
| [`host.json`](host.json) | the members, the `guest` section, and the `surface` of words |
| [`net.pta`](net.pta) | the prelude: what a script calls |

The crate [`patina-net`](../../crates/patina-net) gives its bundle, backend and front end
(`NetHost`), about as much Rust as the toy's.

## What it declares

A script's units are **parts** on **nodes**: a copy of each part on each node that
carries it (`guest.instances`), so code reaches another node's parts
(`if let d: Node with Door = n { d.Door.open() }`) and adds one (`n.add(Lamp)`), and
finds every node that carries one (`world.all(Door)`, `guest.find.all`). The host knows
each part by its identity, `<mod>::<Part>` (`bells::Bell`), which is how the module
names one to `find.all` and `instances.load` whichever way the code wrote it, so two
mods' `Bell`s are never mixed up (`conformance/net/mods_same_name`). A call onto
another node's part is routed through the host (`guest.mods.call`), a run of its own on
that node: it may wait, start a task and `emit` there, and a paused call may wait for
another node's event (`wait d.Door.opened`), carried between the runs as an answer
(`guest.tasks.signals`). When a node goes away, the host sends its gone notice
(`guest.instances.gone`), and a call waiting on one of its events ends with `none`
(a plan's `gone 3 after 2`).

| Word | Class | What it shows |
|---|---|---|
| `part` | kind `attached`, receiver `node` | a unit on a node; `on beat` is its every-tick form |
| `slot` | kind `per_handle` | behaviour for one handle at a time, with no state (P0223, P0478) |
| `table` | kind `records`, `in_folder` | data files of a struct: `table Step in "steps/"` (P0610 to P0620, P0632) |
| `credit` | kind `conserved` | a conserved amount, refused: the host keeps no ledger (P0983) |
| `local` | modifier `side` | a part on the local machines (P0223, P0853, P0854, P0856, P0909) |
| `shared` | modifier `replicate`, audiences `owner` and `viewers` | a var or event the local machines have (P0406) |
| `ahead` | modifier `rollback`, on `press` and `release` | a handler run ahead on the presser's machine; `main { }` inside it (P0830, P0844) |
| `adds` | modifier `tick_sum` | a case's value that equal raises add up (P0494 to P0497) |
| `either` | modifier `ref_way_out` | a list of refs of which one is enough (P0631) |
| `sole` | modifier `affine` | a unique struct (P0726, P0985) |
| `ask` | trigger family `call` | a call another side makes, sent by a `Peer` (P0512, P0513) |
| `press`, `release` | host events of an input `Action` | input (P0507, P0509) |
| `crew_kind` | group kind | a var shared with a crew (P0219) |

Its prelude adds a member the host only sets (`node.glow`, P0226, P0227), an editor's
placed `Anchor` (P0413), a `Crew` a setting holds by its lasting id (the
`group` role), a trait the host takes as 16 bytes at most (`Tween`, P0427,
P0851), a type called by name (`Batch.mint`, P0467), and a member it hasn't built
(`log.keep()`, the warning P0905).

## What it lacks

- **`print`:** it names no `guest.print`; its scripts write with `log.line(…)` (P0988).
- **Random numbers:** no `guest.random` (P0982).
- **A ledger:** no `guest.ledger`, so its `credit` amounts and the unique values a var
  would keep are refused where they are written (P0983, P0985).
- **A store and snapshots:** a host of instances keeps each copy's bytes itself, so it
  names no `guest.persist` or `guest.snapshot`. It releases over those bytes instead
  (`guest.instances.upgrade`, below).

## The guest

`run(entry, handle)` runs a body about a node. `upgrade(handle)` upgrades the copies an
older release kept on a node: the host calls it for each node when it releases a new
build, so a part may write `upgrade(old)`. `guest.tasks` resumes each node's paused
calls (`resume(handle, now)`) and carries answers between runs (`signals`);
`guest.mods` routes calls and events between mods; `guest.transactions` makes every run
a transaction; `guest.fault` (`log.fault`) hears where a run faulted, as a site of the
module's site table, and why. [Writing a host](../../docs/hosts.md) says what each member does.

## The runner

`patina_net::run` runs a program on the net host, on many nodes, in two tiers: the
interpreter, a world for each mod on each node, and the core modules on wasmi, a pool
of instances of each mod over the host's copies, one for each depth of calls in
progress. A program is one mod, its later versions after `// next version` lines, or
several mods, each after a `// mod <id> uses …` line as the toy's are; a part and a
body of several mods are named by their mod (`bells::Bell`). Its `// run:` line makes
the nodes and says what happens: `beats`, `reload`, `release` (the next version taken
up, each node's copies upgraded, or the release refused when an upgrade faults), `gone`
and the `call` run last. Each beat runs every part's `on beat`, then its timers due (`on
every 0.3s`: every whole count of beats nearest the interval the core worked out, at
ten beats a second), then the paused calls due, mod by mod. The conformance test
(`crates/patina-net/tests/conformance.rs`) runs each program of `conformance/net/` on
both and on the components themselves (wasmtime), and holds the three to one
transcript.
