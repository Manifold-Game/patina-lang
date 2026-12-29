# Writing a host

A **host** is the program that runs Patina code: an engine, a game, a tool. Patina's
compiler knows no host. A host describes itself, and the compiler builds scripts against
that description into a WebAssembly component the host loads. This page takes a host
author from nothing to scripts running. Two worked hosts go with it:

- [the toy host](../hosts/toy/README.md), a complete host in four files, step by step;
- [the net host](../hosts/net/README.md), the core's second test host: many nodes, a
  local side, replication, rollback, records and input, and none of the toy's `print`,
  random numbers or ledger, so the error catalogue's examples build on one host or the
  other;
- [the Bevy host](https://github.com/Manifold-Game/patina-bevy), Patina scripts as
  components on Bevy entities, in its own repository: a starter that shows hosting
  Patina is easy, for the community to grow.

The language itself, as scripts see it on any host, is [the reference](reference/README.md).

## The three layers

A host gives the compiler three things, from the most to the least declarative. Each
layer's default is the empty case, so a host goes from data only, to data and a
dialect, to a backend of its own.

| Layer | What it is | Who needs it |
|---|---|---|
| **Data: the host bundle** (`patina-host`) | `host.json` (the members, how the host runs a script, and the `surface` of words), a WIT package, and a prelude `.pta` | Every host. A data-only host is a complete host. |
| **`Dialect`** (`patina-sema`) | A Rust trait for checker rules too semantic for tables: joins with definition files, flow analyses, calls the host checks itself | Hosts with rules beyond the tables. Manifold has many; the toy and Bevy have none. |
| **`HostBackend`** (`patina-backend`) | A Rust trait for lowering names, extra build steps, and linking what the host loads | Every host that builds code. The core's `GenericBackend` (`patina-link`) is one, driven by the bundle alone. |

The toy and Bevy hosts are data plus the generic backend: about a hundred lines of Rust
each, none of which compiles Patina.

## From zero to running

### 1. Say what your engine gives a script: WIT

A host's functions are a [WIT](https://component-model.bytecodealliance.org/design/wit.html)
package: the imports a script may call, and a world whose exports the host calls.

```wit
package toy:host@0.1.0;

interface console { print: func(msg: string); }
interface clock { now: func() -> s64; }

world toy-guest {
    import console;
    import clock;
    export run: func(entry: string) -> s64;
}
```

`run` is the one export every generic host has: the host calls it with a body's
qualified name (`Counter.tick`) and gets that body's `int` back, or 0.

The generic backend carries strings, numbers, bools, records, options and results the
canonical ABI's way, and three values of a profile's own: the carrier as a `u64`, a
quantity as a float in its SI unit, and a flat layout (a vector) as a record of as many
fields. A WIT type it can't carry is refused when the host loads, with the reason.

### 2. Name each function in Patina: the prelude

```text
host type Console: unit
host let console: Console = "toy:console"
// Show one line.
host fn Console.print(msg: string) = "Console.print"

host type Clock: unit
host let clock: Clock = "toy:clock"
host fn Clock.now() -> int = "Clock.now"
```

`host type` declares a type and how it is carried; `host let` a global or, on a type, a
property; `host fn` a member function; `host event` an event a kind hears. The string
after `=` is the member's key in `host.json`. Comments above a line are what an editor
shows. See [A host's words](reference/host-words.md#the-prelude).

### 3. Join the two: `host.json`

```json
{
  "contract_version": "0.1.0",
  "types": {
    "Console": { "members": {
      "print": { "function": "toy:host/console#print", "sides": "stage", "call_modes": ["write"] }
    } },
    "Clock": { "members": {
      "now": { "function": "toy:host/clock#now", "sides": "stage", "call_modes": ["read", "write"] }
    } }
  },
  "guest": { "world": "toy:host/toy-guest", "entry": "run", "print": "Console.print" },
  "surface": {
    "kinds": { "actor": { "class": "attached", "shape": "body" } },
    "sides": { "stage": { "role": "authority" } },
    "reserved": ["actor"],
    "words": { "holder": "actor", "holders": "actors" },
    "lowering": { "members": {
      "toy:console": { "inline": "nothing" },
      "toy:clock": { "inline": "nothing" }
    } }
  }
}
```

- **`types`**: each prelude type's members, each with the WIT function behind it
  (`package/interface#function`), the sides that may call it, and its call modes
  (`read` for code that only reads, `write` for code that changes things). A member
  the host may refuse says `"refuses": true` ([A call the host
  refuses](#a-call-the-host-refuses)).

#### A call the host refuses

Every host call's answer is read. A member that can't always do what it is asked
says so, and its WIT function answers a `result` whose error is the host's reason:

```json
"spend": { "function": "toy:host/store#spend", "sides": "stage", "call_modes": ["write"], "refuses": true }
```

```wit
spend: func(key: string, count: s64) -> result<s64, string>;
```

The prelude declares what it gives when the host lets it (`host fn Store.spend(key:
string, count: int) -> int`), so a script calls it as any member. When the host
answers `err`, the run fails at the call's line, saying what was refused and the
host's words, through `guest.fault`: `scripts/t.pta:16: `Store.spend` was refused:
`coins` keeps 1, less than 3`. What the run changed isn't kept, and nothing after the
call runs (`conformance/core/refused.pta`). A member that refuses can't also fail with
an enum: a script handles a failure, and a refusal is the host's. A host that names no
`refuses` answers every call with its value alone, and a WIT `result` there is an
error when the host loads, unless the member `fails`.
- **`guest`**: how the host runs a script ([below](#the-guest-section)).
- **`surface`**: the words scripts write ([below](#the-surface-profile)).

### 4. Build

```rust
use std::sync::Arc;
use patina_backend::{HostBackend, PreludeSource, ShapeLedger};
use patina_db::Db;
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;

let wit = WitSources { packages: vec![("toy".into(), vec![("toy/toy.wit".into(), WIT.into())])] };
let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit)?;
let prelude = PreludeSource { name: "toy.pta".into(), text: PRELUDE.into() };
let backend = Arc::new(GenericBackend::new("toy", bundle, prelude)?);

let mut db = Db::new(backend as Arc<dyn HostBackend>);
db.set_file("scripts/main.pta", source);
let build = db.build("game", &ShapeLedger::default());
// build.diagnostics: every error and warning, with its code (P0301) and range.
// build.linked: the component (`.component`) and its core module (`.core`).
```

`patina_link::generic::GenericLinked::of(&linked)` gives the mod's units, each with its
handlers (`on start`, `on tick`, timers), so the host knows what to run and when.
`crates/patina-toy/src/build.rs` is this step whole; the Bevy host's `src/compile.rs`
([patina-bevy](https://github.com/Manifold-Game/patina-bevy)) is the same step for Bevy.

### 5. Run

Instantiate the component (wasmtime's component model, or the core module on any wasm
runtime with the canonical ABI's glue), answer its imports, and call `run`:

1. once at start, `run("<Unit>.start")` for each unit with an `on start`;
2. each tick or frame, `run("<Unit>.tick")` for each unit whose handler form or timer
   is due;
3. whenever the host wants a value, `run("<Unit>.<fn>")` for a function.

What a run raises is told to the host, which runs each handler of it after that run,
in a run of its own ([Events](#events)). A run that faults
traps: under wasmtime, make a fresh instance before the next run; no state is lost,
since it is kept where the next sections say.

### 6. A command line

A person types `patina`, whichever hosts they have. That `patina` is the front-end
(`patina_cli::front`, a binary of `patina-cli`): it works out which host a project
belongs to and runs that host's own program, `patina-<id>`, with the command line
unchanged. Your host joins by installing a program named `patina-<id>`; nothing in the
front-end needs to know it.

**Your program.** `patina_cli::main_with(&[&MyHost])` is a whole host program: `fmt`,
`--version`, `--describe` and your own commands. A host implements
`patina_cli::HostFactory`: its `id`, whether it `claims` a project folder, its `usage`,
its `version`, the manifest files it owns (`manifests`, none by default) and
`run(cmd, args)`. Name the binary `patina-<id>`. The toy's is `patina-toy`, from
`crates/patina-toy/src/factory.rs`. A program not built on `main_with` joins by speaking
the protocol below.

**Which host a project is.** For the path a command names (else the current folder), the
front-end walks up to the nearest folder holding a manifest:

- a manifest a known host owns (Manifold's `mod.toml`) is that host's project;
- a `patina.toml` is the project of the host its `[package] host` names. One that names
  no host is an error, as is a `host` that is not a host id: a lowercase word, a letter
  then letters, digits and `-`, at most 32 characters. An id is never a path.
- with both in one folder, the owned manifest wins.

`--host <id>` names the host instead, and is taken out of the command line. A host that
keeps the core's convention, `patina.toml` with `host = "<id>"`, owns no manifest and
needs no registration. Known hosts are the linked ones and the front-end's siblings; a
host found only on `PATH` that owns a manifest is linked once with `patina hosts link`.

**Which program runs it.** For host `<id>`, the first of:

1. a link: `patina hosts link <id> <path>` records a development build in `hosts.toml`,
   in the per-user configuration folder (`%APPDATA%\patina` on Windows,
   `~/Library/Application Support/patina` on macOS, `$XDG_CONFIG_HOME/patina` or
   `~/.config/patina` elsewhere);
2. a sibling: `patina-<id>` in the front-end's own folder, as an installer puts the two;
3. `patina-<id>` on `PATH`, with `PATHEXT`'s extensions on Windows (so a `.cmd` or
   `.bat` works; it runs through `cmd /c`).

`PATINA_HOME`, when set, is the folder for both `hosts.toml` and the describe cache.

**The protocol.** Version 1, `patina_cli::HOST_PROTOCOL`:

- `patina-<id> --describe` prints one line of JSON and exits 0:

  ```json
  {"patina-host":1,"id":"toy","version":"host toy (contract 0.1.0, `toy:host@0.1.0`)","manifests":[],"usage":["check [<dir>]","build [<dir>]","run [<dir>] [<entry>] …","lsp"]}
  ```

  `patina-host` is the protocol's version, `id` the host's (it must be the `<id>` the
  program is named for), `version` its `--version` text (it may hold several lines),
  `manifests` the files it owns, and `usage` its commands, one an item, which
  `patina help` lists. Only `patina-host` and `id` are required. `main_with` answers
  from `HostFactory`; a program carrying several hosts describes the one `--host`
  names, else the one its own name (`patina-<id>`) names.
- The front-end caches each answer in `hosts.json` in the per-user cache folder
  (`%LOCALAPPDATA%\patina`, `~/Library/Caches/patina`, `$XDG_CACHE_HOME/patina` or
  `~/.cache/patina`), by the program's path, size and modified time, so a program is
  asked once per build, not once per command.
- A program whose `patina-host` is newer than the front-end's is refused with "update
  patina"; one older than the front-end still supports is refused with "update the
  host". A program that answers with another id, or not at all, is not run.
- The arguments pass through unchanged, `--host <id>` taken out.
- `PATINA_PROGRAM=patina` is set, so the host's messages and usage name the command
  the person typed (`patina run`, not `patina-toy run`); `main_with` reads it.
  `PATINA_DISPATCH` holds the ids dispatched through, comma-separated: a copy of the
  front-end installed as `patina-<id>` refuses to run, and a chain deeper than eight is
  taken for a loop.
- The exit code is the host's. On Unix the front-end `exec`s the program, so signals and
  job control are the host's too. On Windows it starts the program on the same console,
  ignores Ctrl+C and Ctrl+Break while it waits (the console sends them to both; the host
  decides), and exits with the program's code.

**Making a project: `new`.** `patina new <path> [--host <id>]` has no project to route
by, so the front-end picks the host itself: `--host`'s if given; else, when exactly one
host is installed (a link, a sibling, or a `patina-<id>` on `PATH` that answers
`--describe`: this is the one command that looks through `PATH` for hosts), that one;
else it lists the installed hosts and says to pick one with `--host`. It then runs
`patina-<id> new <path> …`, the arguments unchanged but for `--host`, as it runs any
command. A host makes projects when its `--describe` `usage` lists `new` (a line whose
first word is `new`); `patina new` on a host whose usage doesn't is refused, saying
that host can't make projects. A host's `new`:

- makes a project folder at `<path>`, with the host's manifest and a first script that
  runs as it is: the host owns its template;
- refuses a folder that is there and holds anything, a file at `<path>` too, so nothing is
  ever overwritten; a new folder, or an empty one, is fine;
- takes the last part of `<path>` as the project's default name or id; a host may take
  an option to name it otherwise (the toy's `--name <name>`), and refuses a name it
  doesn't allow, saying what it allows;
- prints what it made, a file a line, and the next commands to type (the toy's last
  line is `` next: `patina run <path>` ``), and exits 0; a refusal goes to standard
  error, with a non-zero exit code.

The toy's is `patina new <path> [--name <name>]`: `patina.toml` and `scripts/main.pta`
from `hosts/toy/template/`, the name a lowercase word (`crates/patina-toy/src/new.rs`).

**The front-end's own commands.**

| Command | Does |
|---|---|
| `patina fmt [--check] [paths]` | formats; needs no host |
| `patina --version` | its version and folder, then each known host's version |
| `patina new <path> [--host <id>]` | a new project at `<path>`, made by host `<id>`, else by the only host installed |
| `patina hosts [--json]` | every host it can find: id, how found (`link`, `sibling`, `path`), program, version, owned manifests |
| `patina hosts link <id> <path>` / `unlink <id>` | record or remove a development build; the program must describe itself as host `<id>` |
| `patina which [<path>] [--json]` | the host for a path, its program, the project folder and the manifest that decided |
| `patina help` | its usage, then each known host's commands |

Every other command goes to the path's host. The front-end's own failures exit with 2.

**`patina hosts --json`**, for editors: what an editor offers when it makes a project.
It prints one line of JSON, a list with an object for each host found, in the order
`patina hosts` lists them:

```json
[{"id":"toy","version":"host toy (contract 0.1.0, `toy:host@0.1.0`)","program":"C:\\src\\patina-lang\\target\\debug\\patina-toy.exe","found":"sibling","manifests":[],"usage":["new <path> [--name <name>]","check [<dir>]","…"],"error":null}]
```

`version`, `manifests` and `usage` are what the program answered to `--describe`, so a
host makes projects when one of its `usage` lines starts with `new`. `error` says why a
program found can't be run (it doesn't answer `--describe`, or speaks a protocol this
`patina` doesn't): then `version` is `null` and the lists are empty. With no host found,
the list is empty.

**`patina which --json`**, for editors. It prints one line of JSON on standard output.
Found:

```json
{"host":"toy","program":"C:\\src\\patina-lang\\target\\debug\\patina-toy.exe","project":"C:\\learn\\garden","manifest":"C:\\learn\\garden\\patina.toml","found":"link"}
```

`found` is `link`, `sibling` or `path`. With `--host <id>`, `project` and `manifest` are
`null` unless a project of that host is at or above the path. Not found, it exits 2 and
prints:

```json
{"error":"this is a project for the \"toy\" host, and no patina-toy is installed","kind":"not-installed","hint":"install it with `cargo install --path crates/patina-toy` in a patina-lang checkout, or name a built one with `patina hosts link toy <path>`","host":"toy","project":"C:\\learn\\garden","manifest":"C:\\learn\\garden\\patina.toml","notes":[]}
```

`error` and `hint` are what a person reads; `host`, `project` and `manifest` are what the
front-end had worked out (`null` when it hadn't); `notes` names known hosts that could not
be asked what they own. `kind` is one of `usage`, `no-project`, `no-host-named`,
`bad-host-id`, `ambiguous` (a folder holds manifests of two hosts), `not-installed`,
`broken-link` (a link names a file that is gone), `not-a-host`, `protocol`, `loop`,
`config` (`hosts.toml` can't be read) or `io`.

## The guest section

`guest` says what a mod's component is to a host built by the generic backend. Every
field but `world` and `entry` is optional; a host that leaves one out can't link the
scripts that need it, and the link says why.

| Field | Shape | Means |
|---|---|---|
| `world` | `"pkg:name/world"` | the WIT world the component is built for |
| `entry` | `"run"` | the export that runs a body: `func(entry: string) -> s64`, or with `handle: u64` on a host of instances |
| `print` | a member key | where the core's `print(…)` goes: a member that takes one `string`; a warning's line starts `warning: ` and an error's `error: ` |
| `persist` | `{ "load": key, "save": key }` | the members that load and save a var a `persist` modifier marks, keyed `<unit>.<var>`, and each unit's release beside them, keyed `<unit>--version` ([Releases and upgrades](#releases-and-upgrades)); each a WIT function, `load: func(key: string) -> option<list<u8>>` and `save: func(key: string, value: list<u8>)`, whose bytes are one record of the unit-state format |
| `instances` | `{ "load": fn, "save": fn, "gone"?: bool, "upgrade"?: export }` | one copy of each unit per handle ([Instances](#instances)); `upgrade`, the export a release calls for each carrier ([Releases and upgrades](#releases-and-upgrades)) |
| `find` | `{ "all"?: fn, "near"?: fn }` | which handles carry a unit, and which of them are near a place ([Finding carriers](#finding-carriers)) |
| `random` | fn | the host's seeded draw `random(…)` takes its numbers from ([Random numbers](#random-numbers)) |
| `fault` | fn | `func(site: option<u32>, why: string)`: what a run that faults says before it traps, the site it faulted at (a number the module's site table turns into its file and line) and its reason with the values it names ([Memory, faults and runaway code](#memory-faults-and-runaway-code)); a host that names none hears only the trap |
| `transactions` | `"pkg:name/interface"` | the interface each run begins and ends as a transaction through, so a run that fails is undone ([Runs as transactions](#runs-as-transactions)); a host with a ledger, or that carries calls between mods, names it |
| `ledger` | `"pkg:name/interface"` | the interface that keeps conserved amounts and the unique values vars keep, changed as part of each run's transaction ([Conserved amounts: the ledger](#conserved-amounts-the-ledger)) |
| `tasks` | `{ "resume", "wake", "rate", "cancel", "signals"? }` | how paused calls are resumed ([Paused calls](#paused-calls)), and how an answer reaches a paused call of another mod's function ([Waiting calls between mods](#waiting-calls-between-mods)) |
| `snapshot` | `{ "save": export, "load": export }` | the exports a host of singletons saves and loads a mod's whole state through |
| `fire` | an export | the export the host fires its own events through ([Events the host fires](#events-the-host-fires)) |
| `mods` | `{ "call", "serve", "loaded"?, "things"?, "near"?, "raise"?, "hear"? }` | how mods loaded together call each other, find what offers a trait, ask which mods are loaded ([Calls on a data-only host](#calls-on-a-data-only-host)), and how a mod's events reach their handlers, its own and other mods' ([Events](#events)) |

## The surface profile

`surface` is every word a host adds to the language. The parser never reads it: it reads
a host's words by their shape, so formatting and an editor's syntax features need no
host. The checker reads it after parsing. Every table is optional; an empty profile is
a host whose scripts are the core language alone. JSON carries it, so a plug-in can
generate it without a Patina parser.

| Field | Holds | Toy | Manifold |
|---|---|---|---|
| `version` | the profile format's version; this compiler reads `1` | `1` | `1` |
| `kinds` | declaration words, each a [kind](#kinds) | `actor` | `component`, `block`, `item`, `brush`, `gizmo`, `amount`, `data` |
| `modifiers` | words before a declaration, member, field or case value, each a [modifier](#modifiers) | `saved`, `sole` | `sync`, `client`, `predicted`, `unique`, `sum`, `any` |
| `sides` | where code runs, each `{ role, refuses }` ([sides](#sides-and-contexts)) | `stage` | `server`, `client`, `editor` |
| `contexts` | words before a block statement, each `{ side, within, begin, end }` | | `server` |
| `trigger_families` | words between `on` and a name, each `{ class: "call" }` | | `request` |
| `trigger_options` | labelled values after a timer's interval, each `{ class: "chance" }` | | `chance` |
| `var_clauses` | words after a var's starting value, each `{ class: "merge" }` | | `merge` |
| `handler_forms` | `on <word>` with no event, each `{ class: "every_tick" }` | `tick` | `tick` |
| `types` | how prelude types are carried, the host's handles, its clock literal and units ([types](#types)) | | `Entity`, `Player`, `TimeOfDay`, `t` |
| `reserved` | words no script may use as a name | `actor`, `saved` | `sync`, `component`, … |
| `words` | the nouns core messages fill in, by role (`holder`, `holders`, `carrier`, `host`, `host's`, `authority`, …) | `actor` | `component` |
| `host_forms` | members whose calls the host's dialect checks itself, by target or a prefix ending `*` | | `guest:spawn`, … |
| `lowering` | what the compiled code does for a member beyond a call ([lowering](#lowering)) | `inline: "nothing"` for its units | many |
| `marks` | comments the dialect writes after a `pub fn` on the published surface, each `{ on: "fn", breaking }` | | `predicted` |
| `globals` | which of the prelude's globals (`host let`) plays each role the core's rules name: `world` (`all(T)`, `count(T)`, a data script's units, the `bare` functions) and `data` (`all(Kind)`, `revision(Kind)`); a role no global plays is a rule the host's scripts never meet | `world` | `world`, `data` |
| `event_roles` | which of the prelude's events plays each role the core's rules name: `settings_changed` (heard when a unit's own setting is tuned; a unit with none never hears it, P0501) | | `settings_changed` |
| `asset_roles` | which of the host's asset kinds plays each role the core's rules name: `narrowed_carries` (the kind whose assets list the units a narrowed handle carries, so `player.Purse` reads without a narrowing match) | | `player_component` |
| `saved_kinds` | which word of the reload shape (`PATINA_SAVE_SHAPE`) a host's saved kinds are written with: `handle` (a lasting handle the host keeps by its id) and `asset` (an asset kept by its key); a reload converts a kept value to one of them only when the host names it | | `EntityRef`, `AssetRef` |
| `part_waits` | a host part's event code may wait for (`let a = wait mover.arrived`), with the host event that wakes the wait; every other part event is heard by a handler (P0820) | | `PathFollower.arrived` |

### Kinds

| Field | Values | Means |
|---|---|---|
| `class` | `attached`, `per_handle`, `per_handle_with_state`, `tool`, `attachment_for`, `conserved`, `records` | what the checker does with a declaration of it |
| `shape` | `body`, `for`, `in_folder`, `bare` | `W Name { … }`, `W for Type { … }`, `W Name in "folder/"`, `W Name` |
| `side` | a key of `sides` | the side its code runs on; the authority's when absent |
| `hears.only` | an event | the one event it hears, and nothing else |
| `hears.prefix` | `"Block."` | the host events it hears, by their short names under the prefix |
| `hears.also` | events | host events it also hears by full name |
| `hears.forms` | keys of `handler_forms` | the handler forms it takes |
| `receivers` | `{ name: "carrier" \| "global" }` | names its code reads without declaring them |

### Modifiers

| Field | Values | Means |
|---|---|---|
| `class` | `side`, `rollback`, `replicate`, `affine`, `tick_sum`, `ref_way_out`, `persist` | the mechanism ([A host's words](reference/host-words.md#modifiers)) |
| `on` | `kind`, `kind:<word>`, `struct`, `var`, `event`, `handler`, `case_field`, `field` | where it may be written |
| `side` | a key of `sides` | for a `side` modifier, the side it puts code on |
| `arg` | `{ optional, words, names }` | what may stand in brackets after it (`sync(owner)`) |
| `events` | events | for a handler modifier, the events it may stand on |

### Sides and contexts

A side's `role` is `authority`, `local` or `editor`. Its `refuses` table names effects
its code can't make, each `{ code, message, help }` in the host's own words: `wait`,
`assign`, `emit`, `start`, `host_call`, `remote_call`, `add_unit`, `context`,
`leave_context`, `no_value`. So a host whose sides differ only in what they may do needs
no code:

```json
"sides": {
  "host":    { "role": "authority" },
  "preview": { "role": "local", "refuses": {
    "wait": { "code": "T0001", "message": "preview code runs at once: it can't wait" }
  } }
}
```

A context's `side` is the side its block's code runs on; `within` the modifier class it
may stand inside (`rollback`); `begin` and `end` the backend's entries lowering calls
around the block when the host decides at run time whether it runs.

### Types

| Field | Shape | Means |
|---|---|---|
| `reprs` | `{ word: "entity" \| "unit" \| "handle" \| … }` or `{ word: { flat, vector, plain, unique, counts, name, kept, kept_note, wire } }` | how a `host type X: word` is carried: a core carriage, or a flat layout of `i32`/`i64`/`f64` slots; `counts` names what a `unique` layout's count is in (`items`; `pieces` when absent); `wire` says how a layout's value is written in a call between mods ([Value encoding](reference/value-encoding.md#host-value-types)) |
| `handles` | `{ Name: "carrier" \| "narrowed" }` | handle types scripts name as they name `int`; at most one of each, a narrowed one only with a carrier |
| `aliases` | `{ Other: Name }` | other names of a handle |
| `narrow` | an entry | the backend's function a match on a carrier calls to narrow it |
| `clock` | a type name | the type of the clock literal (`20:00`) |
| `units` | `{ word: "ticks" }` | units the host adds; `ticks` counts the host's ticks |
| `crossing` | type names | the prelude's `handle` types whose value means the same in every mod's run, so a call between mods carries it |
| `lasting` | `{ Name: "machine" \| "session" \| "saved" }` | how long a `handle` type's value lasts, so what a var may keep of it (one machine's when absent) |
| `traits` | `{ Trait: { "bytes": n } }` | the most bytes a struct offering one of the prelude's traits may take, when the host takes it as bytes of a fixed size (P0851) |
| `script` | `{ "name", "takes" }` | the type data files name a function by (`Script("world.Homes.has_bed")`): a unit's function on the carrier of the host's `world` global, which code calls with one value of `takes` for a `bool` |
| `type_calls` | type names | the prelude's types whose functions code calls on the type itself (`Loot.roll(…)`), beside a `unique` layout's |
| `roles` | `{ role: Name }` | which of the prelude's types plays each role the core's rules name: `place` (three floats: a carrier's position, a direction), `cell` (three whole numbers, written `Cell(x:, y:, z:)`), `place` also built by its name from three distances (`Vec3(x: 1.5m, y: 0m, z: -2m)`), `cell_offset` (a cell plus or minus one is a cell), `conserved_error` (what a `var` split fails with), `group` (a group kind's entry, which no editor places), `marker` (a thing an editor places), `area` (the enum the `area_*` lowerings work on; a match on it needs `else`) |

### Lowering

`lowering.members` maps a member's target (the string after a prelude line's `=`) to
what the code does beyond a call:

| Field | Means |
|---|---|
| `inline` | worked out with no call: `"nothing"`, `{ "axis": n }`, `{ "step": [x, y, z] }`, `{ "direction": [x, y, z] }`, `"random_offset"`, `"area_contains"`, `"area_cells"`, `"area_bounds"`, `"floor_cell"`, `"cell_centre"` |
| `carrier` | the call is handed the run's carrier after its arguments |
| `sited` | the host may refuse the call; it is handed its site and the carrier's lasting id |
| `anchors`, `anchor` | arguments that are places the host may anchor to what it draws |
| `job`, `receiver`, `done`, `event` | a job code waits for: the function that starts it, whether the receiver is passed, the reader of its end, and the event that wakes it |
| `setting_arg` | the label of an argument that names a setting, passed as its index |
| `steady`, `makes_carrier`, `label`, `part` | what the checker reads it as: steady for a run, a maker of carriers, words drawn in the world, a part of a model |
| `bare` | a `fn` member of the `world` global that code calls by its bare name (`now()`) |
| `acts_at_place` | it acts at a place it is given, on no carrier: a bare call where there is no carrier is a call on the run's own |
| `local_gives` | a host type: in a local side's code the call gives a value of it (the handle of what it did on that machine); a `let` that keeps it elsewhere says so (P0303) |

`lowering.tool` names the types and entries a `tool` kind's code reads (Manifold's
brushes).

## Choosing words

Host-declared words are unusual: most engines extend a fixed language with annotations.
In Patina a host owns words, so who owns which word is a rule:

1. **The core owns three lists**, and a profile may declare no word on any of them; a
   profile that does is refused when it loads, naming the word and the list
   ([Lexical structure](reference/lexical.md#words-of-the-language)):
   - its **keywords**: `break`, `continue`, `defer`, `else`, `emit`, `event`, `fail`,
     `fn`, `for`, `if`, `in`, `let`, `match`, `needs`, `on`, `pub`, `return`, `try`,
     `var`, `wait`, `while`;
   - its **words by position**: `every`, `start`, `self`, `struct`, `with`, `until` and
     the rest, words only where the grammar expects them;
   - its **future words**: `const`, `dyn`, `impl`, `macro`, `static`, `yield`.
2. **A future word costs scripts nothing.** It stays a legal name until the core takes it,
   and the core takes a new keyword only in a new edition, so old projects keep
   compiling. Listing it only stops a host from claiming it.
3. **A host's words are its keywords.** List each in `reserved`, so a script can't use it
   as a name and get a confusing error later.
4. **Merging profiles.** A host may build its profile from several sources, such as
   plug-ins that each declare words: `patina_host::words::merge` joins them. Identical
   declarations of one word merge; different ones are a load error that names both
   sources. No word is silently shadowed.
5. **One word, one table.** A word can't be both a kind and a modifier, and every name a
   table refers to (a modifier's side, a kind's handler forms) must exist; the profile is
   checked when it loads.
6. **Prefer the core's neutral nouns** unless your engine has its own: an unfilled
   `words` role reads "unit", "entity", "host".

## Instances

A host of **singletons** (the toy) has one copy of each unit, kept by the module itself
between runs. A host of **instances** (Bevy, an engine with entities) wants a copy of a
unit on each carrier that carries it. `guest.instances` names two functions the host
gives:

```wit
load: func(unit: string, handle: u64) -> option<list<u8>>;
save: func(unit: string, handle: u64, state: list<u8>);
```

The `unit` is the unit's **identity**, `<mod>::<Unit>` (`bells::Bell`): the mod that
declares it, by its id, and the unit by its own name there. Every name the module hands
its host of a unit is its identity (`load`, `save`, and `find`'s `all` and `near`
below), however the code wrote it: code names another mod's unit `Bell`, or
`bells.Bell` where its own mod or another dependency also has a `Bell`, and that
spelling never reaches the host. Split it at `::` to find the mod and its unit; never
match the name alone, or one mod's `Bell` is taken for another's. The call ABI's unit
id is the identity's FNV-1a hash.

The entry then takes the handle: `run(entry: string, handle: u64) -> s64`, and the kind
names the handle among its `receivers` (`"entity": "carrier"`). A run:

1. asks `load` for each unit's bytes on that handle: `none` means the handle doesn't
   carry the unit (it runs on a fresh copy, kept nowhere, that hears no events); an
   empty list means just attached (it starts at its starting values);
2. runs the entry;
3. calls `save` for each copy the run changed.

To attach a unit, keep an empty list for it; to detach it, drop the list. The bytes
keep each var under its name: when the vars change (a script was edited), a new build
reads each var by its name and carries it over ([Swapping a running mod's
code](#swapping-a-running-mods-code)). A host can't keep both `instances` and
`persist`. The Bevy host keeps each copy on the entity's `Scripts` component.

A host of instances also carries code that reaches past its own carrier: `other.Health?`
and `with Health` ask `load` whether a carrier has the unit, by its identity, whichever
mod's unit it is (another mod's state is its own module's to read: a host may answer
another mod's unit with an empty list), and a call of its `pub fn`,
or a read or write of its `pub var`, runs inside the caller's run on that carrier's
copy, loaded and saved around it. `world.all(Health)` is [`guest.find`'s](#finding-carriers).

A host of instances that also routes calls ([`guest.mods.call` and
`serve`](#mods-that-call-each-other-across-languages)) runs such a call through itself
instead: the module calls `call` with its own unit's and function's ids and the target's
handle, and the host routes it back to the same mod (the call table's `own` lines) and
calls `serve` about that handle, a run of its own whose copies are loaded and saved as
any run's. So the function may start a task and `emit`, each on its own carrier, and
one that waits answers the caller's paused call from a task on that carrier
(`guest.tasks.signals`, [Waiting calls between mods](#waiting-calls-between-mods)). A
call on the run's own handle runs in the run itself. The host refuses a call back into
a run in progress, about the same handle or one further out (it traps the caller), so
it keeps one module instance for each depth of calls in progress, or runs the call in
an instance whose state it has saved: the net runner keeps a pool of instances, one for
each depth (`crates/patina-net/src/run`).

A var keeps an entity between runs as its handle, on any host: a generic host's handle
is its lasting id. On a host of singletons, reaching another carrier's unit is refused
where it is written (P0984), and so is asking whether a carrier has one, through a handle
(`e.Health?`) or a narrowing (`if let x: Entity with Health`, a loop's or an arm's
`with`).

## Finding carriers

`guest.find` names the host's functions that find the carriers of a unit, each
optional:

```wit
all: func(unit: string) -> list<u64>;
near: func(unit: string, x: f64, y: f64, z: f64, within: f64) -> list<u64>;
```

Each names the unit by its identity (`bells::Bell`, [Instances](#instances)). `all`
lists every handle that carries the unit, in the host's order: what
`world.all(Health)` and `world.count(Health)` find. `near` lists those within `within`
metres of the place `(x, y, z)`, nearest first: what `world.all(Health, within: 6m, of:
place)` and `nearby` find, the place being the type whose role is `place` (three
floats; the toy's `"roles": { "place": "Vec3" }`). The
module makes each handle an entity of the list, its handle as its lasting id. A host
of singletons names them too: its units' one copy stands on the carriers it lists (the
toy has one spot, handle 0, at the origin). Code that finds a way the host doesn't is
refused where it finds (P0989). Finding what offers a trait by distance
(`world.all(Opens, within:, of:)`) asks `guest.mods.near` ([below](#mods-that-call-each-other-across-languages)),
and is refused on a host that names none.

## Random numbers

`guest.random` names the host's seeded draw:

```wit
draw: func(site: u64, subject: u64, low: s64, high: s64) -> s64;
```

It answers a whole number from `low` to `high`, both in. `site` is a hash of the call's
place in the mod's code, so two calls draw apart; `subject` is the run's handle. The
host knows which mod draws, and mixes that in if it wants each mod's numbers apart. A
host that replays or predicts runs draws from a seed, so a run draws the same numbers
each time; the toy keeps a count of its draws and mixes it with its seed and the site.
`random(in: 1..6)`, `random(in: 0.0..1.0)` and `random(from: list)` all draw through it.
Without `guest.random`, a call of `random` is refused at the call (P0982).

## Runs as transactions

`guest.transactions` names a WIT interface (`"toy:host/transactions"`) of two
functions, which the module calls; scripts never do:

```wit
interface transactions {
    begin: func();
    end: func(keep: bool) -> bool;
}
```

Every run is a transaction: `begin` comes before its code, and `end(true)` after it
has told what it raised, before its vars are kept. Each call that can fail is one
inside it, ended with whether it failed, and so is a call another mod serves. A
transaction undone is the host's to put back:

- **its ledger's cells and held values** ([below](#conserved-amounts-the-ledger)). The
  outermost `end(true)` answers false when the run still holds a value, which it would
  lose: the host undoes the whole run and the module traps;
- **every mod a call entered within it.** A call into another mod is part of the
  caller's run: when the caller, or a call that can fail around the call, fails
  afterwards, the callee's changes are undone with the caller's own, however the
  callee's own run ended. So the host keeps each mod's state (on a host of singletons,
  its `snapshot.save`), its persisted vars, and how much it had queued to hand on
  (events, answers) as they were before the first call into the mod within the
  transaction, and puts them back when the transaction is undone. A transaction kept
  gives what it kept to the one around it, which keeps its own older copy.

A run that traps leaves its transactions open: the host undoes them all. The toy keeps
a copy at each `begin`; a host with a large ledger keeps a journal. A host that names
`guest.ledger` or `guest.mods.call` must name `guest.transactions`, and loads only when
it does.

## Conserved amounts: the ledger

`guest.ledger` names a WIT interface (`"toy:host/ledger"`) that keeps a mod's amounts,
and the unique values its vars keep, outside any one run. Its eight functions have
fixed names and shapes:

```wit
interface ledger {
    mint: func(kind: string, count: s64, reason: string) -> u32;
    take: func(handle: u64, cell: string, count: s64) -> option<u32>;
    put: func(handle: u64, cell: string, held: u32);
    value: func(handle: u64, cell: string) -> s64;
    split: func(held: u32, count: s64) -> option<u32>;
    merge: func(into: u32, other: u32);
    burn: func(held: u32, reason: string);
    held-value: func(held: u32) -> s64;
}
```

- **Cells.** Each var that keeps an amount is a cell, named `<Unit>.<var>`
  (`Bank.vault`); a map's value is a cell of its own, `<Unit>.<var>/<key>`, and
  `<Unit>.<var>/<key>/<field>` for an amount inside a struct the map keeps. `handle` is
  the run's handle, 0 on a host of singletons. The names are the mod's own: a host that
  loads several mods keeps each mod's cells apart (the toy writes `bank::Bank.vault`).
- **Held values.** What a run holds (a minted amount, one taken out of a cell, one split
  off) is a handle the host gives, from 1. A held value lives until the outermost run
  ends, and crosses a call between mods as it is. `merge` and `burn` spend one; a spent
  or unknown handle is the module's error, and the host traps the run.
- **Transactions.** The ledger changes as part of each run's transaction
  ([Runs as transactions](#runs-as-transactions)), so a failed call undoes its own
  part of it. `take` and `split` answer none when the cell or value holds less than
  asked, which is the `fails` of a var's split; the role `conserved_error` names the
  error it fails with (the toy's `StockError`).
- **What it keeps.** An amount as a var's own value or a map's value; a unique struct
  in a map's entry (its plain fields are kept in the module's bytes, its amounts in
  cells, and the checker alone keeps it whole). `mint` and `burn` pass the kind and the
  reason for a host that audits them.

Without `guest.ledger`, an amount type is refused where it is declared (P0983), and a
var that would keep a unique value at the var (P0985).

## Paused calls

`wait`, `wait first` and `start` are the core's. A paused call is kept in its unit's
state, after the vars: on a host of instances, in the bytes `instances.save` is given;
on a host of singletons, in the module's kept memory. The host never sees a task. What
it adds is time:

```json
"tasks": { "resume": "resume", "wake": "toy:host/tasks#wake", "rate": 10, "cancel": "Task.cancel" }
```

- **`rate`**: how many of the host's ticks make a second. The toy has 10, so `wait 1s` is
  ten ticks; Bevy counts milliseconds and says 1000. The module never reads a clock.
- **`wake`**: an import, `func(at: s64)` (`func(handle: u64, at: s64)` on a host of
  instances). At the end of a run or a resume, when the earliest wake changed, the module
  calls it: `-1` when nothing waits, `0` for "at your next resume", else the tick. The
  host keeps that one number per handle.
- **`resume`**: an export, `func(now: s64)` (or with the handle first). When its clock
  reaches the wake, the host calls it; the module runs every paused call that is due, in
  the order they were started, then what they raised.
- **`cancel`**: the prelude member a script cancels a task with
  (`host fn Task.cancel() = "Task.cancel"`). The backend answers it.

A started call's first stretch runs in a resume, never inside the run that started it.
A task's id hashes its unit's name into the high 32 bits and counts the unit's starts in
the low, so ids survive a save and never repeat. Units of one mod whose names hash alike
get a number each. Each kept frame names its function, its
place and its shape: a build that no longer has that place drops the call when the state
is loaded, and tells the host its wake again.

A host of singletons saves a game through `guest.snapshot`: `save-state: func() ->
list<u8>` gives every unit's vars and paused calls; `load-state: func(state: list<u8>)`
puts them into a fresh instance, which then tells `wake`. An empty list starts fresh.

A paused call may also wait for an event: its own carrier's (`wait opened`, `wait
door.opened`) or one the host fires (below). The run that hears the event wakes the
call, which is then due at the next resume (`wake(0)`); the host does nothing more. A
`wait until` is looked at on each resume, so while one waits the module says `wake(0)`
and the host resumes it each tick: it polls.

On a host with no `guest.tasks`, code that waits is refused where it waits (P0980), and a
wait on an event at the event (P0981). A wait for an event of a unit on another carrier
(`wait foe.Health.died`) waits for an answer instead: on a host of instances that
carries answers between runs (`signals`), the carrier's run that raises an event some
code waits for on another carrier sends it (`send`) on a key made of that carrier's
handle and the event, and the waiting call listens for that key. On a host without
both, that wait is refused at the event (P0981).

A carrier can go away while a call waits on one of its events. A host that says so
(`"instances": { …, "gone": true }`) sends the carrier's **gone notice** when it drops
the carrier: an answer with no values (`send`'s way, or straight to `deliver`) on the
key `patina_ir::carrier_gone_key(handle)`, to each handle that listens for it. Every
wait on that carrier's events also listens for the notice, and the resume it makes
finds the carrier gone, so the wait ends with `none` (`wait d.Door.opened ?? -1` gives
-1). Without `gone`, such a wait waits for the event alone. The net runner takes a node
away with `gone 3 after 2` in a plan (`conformance/net/carrier_gone.pta`).

## Events the host fires

A host tells scripts that something happened by firing an event it declares in its
profile, with the values it carries:

```json
"surface": {
  "events": {
    "knock": { "values": [ { "name": "times", "type": "int" }, { "name": "who", "type": "string" } ] }
  }
},
"guest": { "fire": "fire" }
```

Each becomes a host event of the prelude, as `host event knock(times: int, who:
string)` would declare it: a unit's handler hears it (`on knock(times: int, who:
string)`), and a paused call waits for it (`let k = wait knock`, then `k.who`). A
value's type is one a script writes: `int`, `float` or a quantity, `bool`, `string`, or
one of the prelude's enums without values.

`fire` names the world's export the host calls: `func(event: string, payload:
list<u8>)`, or `func(event: string, handle: u64, payload: list<u8>)` on a host of
instances, which fires it at that carrier's units. The payload is the values in order,
as `patina_link::generic::Payload` writes them:

```rust
let payload = Payload::new().int(2).string("ada").into_bytes();
guest.call_fire(&mut store, "knock", &payload)?;
```

A fire is a run. It runs no handler itself: it tells the event back through
`guest.mods.raise`, and the host runs each handler through `hear`, as any event's
([Events](#events)). The paused calls that wait for it wake, and the module tells
`wake(0)` when that made
one due. A name the host declares no event of does nothing. A profile that declares
events names `guest.fire`, `guest.mods.raise` and `guest.mods.hear`, and the host loads
only when the exports have those shapes.

## Memory, faults and runaway code

A host runs a module many times, for as long as the game runs. The generic backend keeps
that bounded:

- **Memory.** The heap is reset after every run and every resume. A singleton host's
  vars and paused calls live in a kept region; an instance host's in the host's bytes.
  A module's memory stops growing once warmed up: `crates/patina-toy/tests/memory.rs`
  and `crates/patina-link/tests/generic_instances.rs` each run a handler 100,000 times
  and check it.
- **Faults.** A run that faults says where and why through `guest.fault` just
  before the trap: a **site**, and its reason with the values it names. The site is a
  number; the module's **site table**, in the debug section the backend writes beside
  the code (`patina.debug`), gives each site's file and line. A host reads it once when
  it loads the module and shows `scripts/bank.pta:9: `+` overflowed: …`:

  ```rust
  let sites = patina_link::generic::sites::SiteTable::of(&component_bytes);
  // in the host's `fault(site, why)`:
  let line = sites.say(site, &why);
  ```

  Which site a fault names: a fault the code foresaw (an int that overflows, a split
  of more than a value holds) is at its own expression; a fault of the runtime's own
  checks (calls that wait nested too deep, a pause that waits for too much, a call
  the host refused) is at the statement that called into the check. The module keeps
  one global for that, set from a constant only before a call that can fail the run
  so; no other statement carries a line. A check at a run's end (a run that would
  lose a conserved value) has no site: the host names the run. A shipped build keeps
  no debug section, so its faults say their reasons alone. A run that faults saves
  nothing, so its vars stay as they were. A trap the host raises inside its own
  function (a call it can't route) is the host's to describe. Under
  wasmtime a trap leaves the instance unusable: make a fresh one before the next run. No
  state is lost, because the state is the host's or the snapshot's.
- **Runaway code.** A handler that never ends is the host's to stop. Under wasmtime, give
  each run a fuel budget (`Config::consume_fuel`, `Store::set_fuel`) and treat running
  out as a fault. The Bevy host's default is ten million per handler; `patina run`'s is
  two thousand million.
- **Too deep, too long, too big.** These trap without a word from the module. A host tells
  them by the engine's trap code (`StackOverflow`, `OutOfFuel`, and an `unreachable` or a
  memory access out of bounds once the memory is near 2 GiB) and says so, as the toy's
  `run::wasm` does.
- **A resumed call that faults** traps the whole resume: nothing it changed is kept, and
  the call stays paused where it was. Stop resuming that handle (the Bevy host sets its
  wake to `-1`) rather than fault on every frame.

## Swapping a running mod's code

A host swaps a running mod's code for a new build of it, when a script is saved, with
the exports it already has: it saves the state from the old instance (`save-state`, on
a host of singletons; a host of instances holds every copy's bytes already), makes an
instance of the new build, and loads the state there (`load-state`). Nothing else is
needed: the new build's decoders carry what they are given.

- **Vars** go across by name: each var reads the bytes saved under its name, else under
  one of its old names (`var left = 0 was stock`). A value of the same type is kept, an
  `int` read into a `float` and a `T` into a `T?` are widened, and a value of any other
  type starts the var again at its starting value. A new var starts at its starting
  value; a saved var the new build doesn't name is dropped. A unit the new build doesn't
  have is dropped; a unit it adds starts fresh, and its `on start` isn't run.
- **Structs and enums** go across by their parts' names. A struct (or an optional one)
  is carried field by field, each field as a var is: kept, widened or started again; a
  new field starts at its starting value, a field gone is dropped, and a struct a field
  holds goes the same way. An enum keeps its case when the new build's enum has a case
  of that name, wherever it stands, and the case's values go across as fields; a case
  the enum lost starts again. A struct or an enum is the same type in two builds when it
  has the same name. A part with nothing to carry starts at its starting value: the
  nearest default around it (a field's), else the var's.
- **Lists and maps** of structs and enums go across item by item, each item by its
  parts' names as a var's struct or enum is; a map's keys and values both. An item has
  no starting value of its own, so one with a part that has nothing to carry and no
  default around it (a case its enum lost, a new field with no default) drops out of its
  list or map, as an entity that is gone does, and so does a map's entry whose enum key
  another entry kept already holds (two cases renamed into one keep the first). A list
  or a map of plain values (ints, strings) is kept, and what it holds is widened as a
  var is (`[int]` into `[float]`, `[string: int]` into `[string: int?]`), however deep.
- **Paused calls** go on in the new code from the wait they are stopped at, when the new
  build has that wait: the same function, the same place in it, the same locals, for
  every frame of the call. Else the call is dropped, so a call never resumes into code
  that moved (M4). A timer whose waiting code was dropped is no longer running, so it
  runs again at its next time.
- **Conserved amounts** stay in the host's ledger, in cells named by the unit and the
  var (`Bank.vault`, `Bank.jars/7`), so a swap that renames a var keeping them must
  move its cells: `patina_link::carry::cell_moves(old, new)` compares the two builds
  and gives each move (`Bank.vault` to `Bank.purse`: a cell and every cell under it),
  which the host applies to its ledger as it swaps. A build that drops such a var or
  its unit, or changes it so it starts again, would leave the amounts in cells no var
  names: `cell_moves` says why, and the host refuses the swap and runs the old code on
  (the compiler says the same at the var first, as P0975). The toy shows both
  (`swap_stock_renamed.pta`, `swap_stock_dropped.pta`).
- **What became of them**, for the host to show: `GenericLinked::carried_from(&old)`
  compares the two builds and gives a note for each var or field (`Den.at.x`) that was
  widened, renamed, started again, added or dropped, for each case an enum lost, for
  each part of a list's or a map's item that makes items drop out
  (`Den.posts[].pinned`, `Den.by_mood[key]`), and for each function whose paused calls
  are dropped
  (`patina_link::carry::Carried`, its `message()` the text, `loses()` whether a saved
  value was lost). The notes come from the builds alone, so a host can show them before
  it swaps.

The same rule reads a saved game into a newer build of its mod. State saved in an
earlier format (`patina-state 3`, a build before stage 32) reads as none: every var
starts again, once.

The toy swaps code in its conformance programs (`swap 4` in a plan; the program's next
version after a line `// next version`), and the Bevy host with `PatinaControl::swap`.

### Releases and upgrades

A swap carries a running mod. A release is a new build of the mod that a game keeps
playing from what the host's store saved, the next time it starts: the vars a `persist`
modifier marks. The generic backend makes each unit's persisted vars one saved part,
which the shape ledger versions like any other: a release whose build changes them
gives the part its next version, and the checker compares the two (P0964, P0970 to
P0974). On a host with a ledger, a map whose values keep amounts is persisted with no
modifier: the ledger's cells outlive the release, and each is named by its entry's key.
A host that loads several mods keeps each mod's keys apart, as it does their cells (the
toy writes `bank::Bank.total`): two mods may each have a unit of one name. After each run the host's store keeps, beside the vars, the version they were
kept at, under `<unit>--version` (`Counter--version`, a key no var has).

A unit that writes `upgrade(old)` reads a copy an older release kept: on a module's
first run, after the persisted vars are loaded by name, the upgrade runs once when the
store keeps an older version than the build's. `old.best` is what the store keeps under
`Counter.best`; an old enum is read by its case's name, and an old field that isn't an
enum, a number, a quantity, a bool or text (a struct, a list) reads as none. A store
that keeps no version has no older copy, so a new game doesn't run it.

A host of **instances** keeps every var of a copy in the copy's bytes, so a release
there carries them all: the saved part of each unit is all its vars. It names the
export it calls when it releases, `"instances": { …, "upgrade": "upgrade" }`, a
`func(handle: u64)` in its world. Every encode of a copy then writes, after the vars, a
record of the version it was kept at (`--version`, a name no var has; a decoder
carrying vars by name skips it). When the host takes up a new build over the copies it
keeps, it calls `upgrade(handle)` for each carrier, a run of its own each: every copy
on that carrier whose record is older than the build's runs its unit's `upgrade(old)`,
`old.x` read from the copy's own record of `x` (a number, a bool, text or an enum; another
type reads as none), and is saved at the new version, so a second call leaves it. A swap
never calls it: a running mod is carried by name alone. When an upgrade traps, the host
refuses the release: it puts every copy back and runs on at the version it had (the
net runner does, and takes up the version after at its next release).

The checker refuses an `upgrade` (P0986) on a host without `guest.persist` or
`guest.instances.upgrade`, and, on a host whose store keeps only marked vars, in a unit
that marks none.

The toy's conformance programs release with `release 4` in a plan: the host keeps its
store, starts the next version from it, and runs its starts
(`conformance/core/release_upgrade.pta`). The net runner's do too, over the copies on
its nodes (`conformance/net/release_upgrade.pta`, and
`conformance/net/release_refused.pta` for a refused one).

## Mods that call each other across languages

A mod calls another mod's `pub` functions as it calls its own, checked at build time,
whichever language each is written in. Four things make that work, and the first three
are the core's, the same on every host:

- **The interface.** Each mod ships its public surface as Patina declarations: its `pub`
  types and the signatures of its `pub` functions, with marks that say what the code
  promises (`@computes_only`, `@waits`). A Patina build writes it into the component's
  `patina:interface` custom section; a mod with no code, such as a contract mod of shared
  types, ships it as `interface.pta` beside its manifest. A dependent's build reads it, so
  a call into another mod is checked like any call, and a new release is graded against
  the last one. [Interfaces](reference/interfaces.md) is the format.
- **The value encoding.** Arguments, results and failures cross as bytes in
  [`patina-wire 1`](reference/value-encoding.md). The `patina-wire` crate encodes and
  decodes it in Rust, with `#[derive(Wire)]` for structs and enums; a host's own value
  types are encoded as its profile's `wire` lists say.
- **The signature hash.** Caller and callee agree on a function's shape by a hash of its
  spelled signature ([Signatures](reference/signatures.md)); `#[derive(Spell)]` spells a
  Rust type the way Patina's compiler does, so both sides compute the same hash.
- **The call itself is the host's.** How a function is named across mods, how a call
  finds its callee and what it may touch is the host's call ABI, built by its backend.
  The generic backend has one, which a data-only host turns on with `guest.mods`
  ([Calls on a data-only host](#calls-on-a-data-only-host)); Manifold's backend has its
  own.

### Calls on a data-only host

A host built by the generic backend links calls between mods when its `host.json`
declares `guest.mods`. Each field names a member of the host's WIT, as `print` does:

| Field | WIT | Means |
|---|---|---|
| `call` | an import, `func(unit: u64, function: u64, handle: u64, args: list<u8>) -> result<list<u8>, list<u8>>` | a call into another mod: the host routes it and answers the callee's result, or `err` with what it failed with |
| `serve` | an export of the same shape | another mod's call of this one's function, run as a run of its own |
| `loaded` | an import, `func(name: string) -> bool` | whether a mod is loaded: what `if mod name` asks of an optional dependency |
| `things` | an import, `func(find: u64, on: option<u64>) -> list<tuple<u64, u64>>` | what offers a trait, on one handle or on all: each one's handle and offering unit |
| `near` | an import, `func(find: u64, x: f64, y: f64, z: f64, within: f64) -> list<tuple<u64, u64>>` | what offers a trait within `within` metres of the place, nearest first, its rows as `things`' (the place is the prelude's `place` role); what `world.all(Opens, within:, of:)` finds |
| `call-struct` | an import, `func(key: string, function: u64, args: list<u8>) -> result<list<u8>, list<u8>>` | a call through a trait value whose struct is another mod's: the host routes it by the struct's key to the mod that declares it, or to the trait's default for a value |

`call` and `serve` come together; `things` and `call-struct` need them, since a thing
found is called through `call` and a struct's value is served through `serve`. Every value crosses as [`patina-wire 1`](reference/value-encoding.md)
bytes, which the host never reads. A call names its target by two ids, each an FNV-1a
hash: the unit's (`<mod>::<Unit>`) and the function's (`<mod>::<Unit>.<fn>`). A call
through a trait names instead the offering unit's offer, the hash of its key
(`game:door`, the value a thing of it carries, so `self` passed where a trait is wanted
is the same thing `things` finds), and `<trait's mod>::<Trait>::<fn>`, whichever mod's
unit offers it. A find by trait names the trait's key and shape, hashed, so a mod built
against another shape of the trait finds nothing.

A linked mod says what it serves, calls and offers in its component's custom section
`patina:calls` (`GenericLinked::calls`, `patina_link::generic::calls::CallTable`). A host
registers each mod's table with the dependencies its manifest declares
(`calls::Router::register`), which refuses, before anything runs:

- a call into a mod the manifest doesn't declare;
- a required dependency that isn't loaded (an optional one is asked with `if mod`);
- a function the callee doesn't serve, or serves with another signature;
- a trait offered for a unit that a mod loaded before it already offers the trait for.
  A glue mod's `extend dep.Unit: Trait` is an `offer` line under the dependency's
  unit's offer, so two glue mods, or a glue mod and the unit's own, are told apart by
  nothing but their mods. The whole trait is compared, by its key, so two mods that
  write different functions of it and leave the rest to its defaults clash too.

A call runs the callee's function in a run of its own, on the same store: its frames
made, the function called, and, when it returns, what it raised heard, its persisted
vars saved and its state kept. When it fails, nothing of that run is kept, and the
caller gets `err`: the failure undoes that call alone, and the caller handles it as it
handles any `fails`. The callee's run is a transaction inside the caller's
([Runs as transactions](#runs-as-transactions)): what it kept lasts only as long as the
caller's run does, so a caller that fails after the call, or a run that faults, undoes
the callee's changes too. Fuel is the run's, so a callee that runs away ends the run
that started it, and a callee that traps traps its caller. A mod already running can't
be called again until its run returns (`Router::enter`): the host traps that call, so a
call never touches its caller's state.

One kind of call is not refused there, since it can touch no state: a struct's function,
and a trait's default for a struct's value, read the value they are given and nothing
else. A mod hands its own struct to another's function, which calls the struct back
while the first mod's run is still going. Those run in a spare instance of the mod, one
the host makes when it first needs it and keeps: `Routed::of_value` says which calls may,
and `Router::enter_routed` which instance runs one (`0` the mod's own, `n` its nth
spare). A mod has at most `calls::SPARES` (8) of them running at once, so two structs
that call each other without end are refused as any call of a running mod is.

A struct crosses to another mod as a trait value: a call's argument of a trait type,
or its answer, holds the struct's key (`<mod>::<Struct>`, the mod that declares it)
and its fields, their length first, as [`patina-wire 1`](reference/value-encoding.md)
says. A call through the trait on a value of another mod's struct goes to the host's
`call-struct`, the struct's key, the trait function's id and, as `args`, the value's
fields with their length, then the call's own arguments. The mod that declares the
struct serves the function its struct writes (its table's `serve` line, unit
`fnv("<key>#struct")`, which the table's `struct` line names with its trait). A
function the struct leaves to the trait's default runs in the trait's mod, the value
its receiver (a `default` line, unit `fnv("<find>#value-default")`), and when the
trait's mod is the one calling, the host answers `err` of no bytes and it runs its
default itself, as it does for a thing. Without `call-struct`, a struct that leaves a
dependency's trait's function to its default is refused where it is declared (P0984),
and a call through a trait value on another mod's struct fails the run.

The toy is the worked case: `patina-toy`'s `run::wasm` routes calls between components
in one wasmi store, and its `tests/mods.rs` runs several mods together on the
interpreter, wasmi and wasmtime ([the toy's README](../hosts/toy/README.md)). On a
host of singletons, a mod reaches its own units directly, never through `call`.

A host registers every mod it runs, a mod running alone too (`Router::alone`): a mod's
table lists each trait its units offer, `pub` or not, and `things` answers a mod's
`world.all(Trait)` from the tables, its own included. A find by a trait without `pub`
names a key only its own mod has, so it finds that mod's units alone.

### Events

A module runs no handler inside the run that raised the event. It tells the host, and
the host runs each handler after that run, whoever raised it: the mod itself, the host
(`fire`) or another mod. `guest.mods` declares the two functions:

| Field | WIT | Means |
|---|---|---|
| `raise` | an import, `func(event: u64, handle: u64, payload: list<u8>)` | an event this mod's run raised: its id, the handle it is about, its values |
| `hear` | an export, `func(handler: u64, handle: u64, payload: list<u8>)` | run one handler of an event, by the handler's id, with the event's values |

A `pub` event of a `pub` unit is also heard by the mods that depend on its mod
(`on vault.paid(amount: int)`). An event's id is the FNV-1a hash of
`<mod>::<Unit>.<event>`; its values are
[`patina-wire 1`](reference/value-encoding.md) bytes. A mod's call table lists the
events it tells other mods, the handlers of its own events (`hear-own`) and those of
others' (`hear`), each with the handler's id and name. The router refuses a hearer built
against another shape of the event (`Router::register`), and
`Router::hearers(from, event)` answers who hears what mod `from` raised: the mod, the
handler's id and its name (`by`), in the order to run them. The raising mod's own
handlers come first, then the other mods' in the order they were loaded.

The host's part, once the outermost run has ended:

1. Take each event in the order it was raised. For each of its hearers, call that mod's
   `hear(handler, handle, payload)`. Each call is a run of its own.
2. What those runs raise joins the back of the queue.
3. When a handler faults, undo that run alone and drop what it raised. The run that
   raised the event is kept, and the other handlers still run. Report the fault under
   the handler's name. A wasmtime component can't be entered again after a trap, so
   make a fresh instance before going on.
4. What an undone transaction raised is dropped with it.
5. Bound the queue. Two handlers that raise each other's events never end, and since
   each is a run of its own, no run's fuel stops them. The toy stops after 100,000
   deliveries, which is a fault.

Without `raise` and `hear`, a handler of any event is refused at the event (P0984).

A **trait's event** (`on Weighs.tipped(w, by: int)`) crosses the same way, by the trait
rather than the unit. A unit that offers a `pub` trait (or a dependency's) and raises
one of its events tells it a second time, under the trait's id: the FNV-1a hash of the
trait's find id (its key and shape, as a find by trait names it) and the event's name
(`calls::trait_event_id`), its bytes the raising thing's (as `things` lists it: its
handle and its offer) before the event's values. A mod that hears the event through the
trait hears it by that id, whichever mod raised it, and depends only on the trait's
mod. Its table writes these as `raise-trait` and `hear-trait` lines; the router checks
nothing of who raises one, since a raise of another shape of the trait has another id.
The mod's own handlers of it through the trait hear the unit's own event instead, the
thing made from the run's handle and the unit's offer, and the host hands the trait's
id to every *other* mod that hears it, as any event.

A mod may also **wait** for a dependency's event (`wait vault.paid`, or `wait
d.Vault.paid` on an entity value) when the host carries answers between runs too
(`guest.tasks.signals`, [Waiting calls between mods](#waiting-calls-between-mods)).
The raising mod can't know which of the mods built against it wait, so its run sends
each event it tells other mods twice: to `raise`, and with the same bytes to `send`,
on the key `patina_ir::carrier_event_key(handle, id)` (the carrier the event is about,
0 on a host of singletons, and the event's id). A waiting call listens for that key,
on its own carrier for a need's event and on the entity's for one on an entity value;
the host hands the answer to each handle that listens, as any answer, and drops it
when none does. So nothing new is declared: a host with `raise`, `hear` and `signals`
wakes the wait, and one without them refuses it at the event (P0981). The wait hears
what is sent after it began: an event raised by a call it made just before, in its own
run, comes after that run, so it wakes the wait. A wait on an entity value's event
also listens for the carrier's gone notice ([Paused calls](#paused-calls)).

### Waiting calls between mods

A mod may call a dependency's function that waits (`let total = belt.haul(3)`, where
`haul` waits) when the host carries an answer from one run to another, which
`guest.tasks` declares:

```json
"tasks": { "…": "…", "signals": { "send": "toy:host/tasks#send", "listen": "toy:host/tasks#listen", "deliver": "deliver" } }
```

| Field | WIT | Means |
|---|---|---|
| `send` | an import, `func(key: u64, payload: list<u8>)` | an answer, sent on a key |
| `listen` | an import, `func(keys: list<u64>)`, the handle first on a host of instances | every key this handle's paused calls wait for, told at a run's end when it changed and after a load |
| `deliver` | an export, `func(key: u64, payload: list<u8>)`, the handle first on a host of instances | an answer on a key the handle listens for |

The call goes through `call` and `serve` as any call between mods does, its signature
marked as waiting. The callee doesn't run the function inside the call: it starts a
task of its own that does, and answers at once with the **key** the result will come
on (its unit, the task and the handle, hashed, the top bit set; no event's key has it).
The caller's call pauses on that key. When the callee's task returns, its run sends the
result on the key; the host hands it, after that run, to the `deliver` of each handle
listening for it, and the caller's paused call resumes with it at its next resume. Both
sides keep their paused calls across a save and a reload. A cancelled caller leaves the
callee's task running, and its answer finds no one listening; a function that waits
can't fail, so an answer is always a result. Without `signals`, such a call is refused
where the dependent makes it (P0980); a mod with a `pub fn` that waits builds either
way, and its own code starts it as any call that waits.

A toolchain for another language joins in two directions:

1. **It writes an interface** for the mods it builds: version 4 text whose header names
   it as the producer (`producer=cargo-mod/0.3.1`). It says what a Patina mod's says,
   code apart (P0239): a unique struct, whose rule (handed over, never copied) its own
   side keeps; a struct offering a trait, whose calls the host routes to its mod; and a
   unit leaving a function to a trait's default, which runs in the trait's mod.
   Conserved amounts and the host's unique values cross as handles the host keeps, and
   a function may wait where the host's calls between mods can pause.
   `patina interface check <file>` runs on it the checks a dependent's build runs, for
   the toolchain's own tests.
2. **It reads an interface** to call a Patina mod: it generates its language's types and
   call stubs from the declarations, encoding with `patina-wire` and hashing the
   signatures as the spec says.

Manifold's engine is the worked case: its `cargo mod` writes a Rust mod's interface from
`#[pub_fn]` functions and generates Rust bindings from a Patina mod's, so a Rust mod and
a Patina mod call each other with no glue
([Mixing Rust and Patina mods](https://github.com/Manifold-Game/manifold/blob/exp/agnostic-interop/docs/architecture/rust-and-patina.md);
the design is [the mod-interfaces proposal](proposals/2026-12-07-mod-interfaces.md)).

## Beyond data: `Dialect` and `HostBackend`

A host whose rules are tables needs neither trait. When it does:

- **`Dialect`** (`patina_sema::dialect`) is asked at fixed points of the checker, always
  at leaves, never inside its recursive descent: `item` for each declaration of the
  host's kinds; `enter_body` and `finish_body` around each body, with state of its own;
  `resolve` for a member or a word call the tables don't answer; `place` for an
  assignment to a host property; `wait_for` for a wait on a host job; `host_call` before
  and after a host call's arguments; `effect` for each effect a body makes; `mod_bodies`
  for whole-mod analyses over a summary the core computes; `data_refs` for the places
  the mod's data files name its code, which an editor's rename follows; `value_marks`
  for the values its rules mark for an editor (`unchecked`, beside the core's own
  `spent`). Plug-ins see narrow facades (`ItemApi`, `BodyApi`), never the checker. A host
  declares the error codes its dialect raises (`HostProfile.codes`); a code the core owns
  can't be one. `DataOnlyDialect` is the default: every hook is "nothing".
- **Where a host keeps its own data.** What its data files hold goes in the assets
  (`Assets::data`/`data_mut`, one value per type, merged when a dependency's assets
  join the mod's); what it learns of one unit goes in the unit's `ext` (`KindData`,
  hashed into the unit's shape, and `names_fn` when the host's data names one of the
  unit's functions, so it is never left out of a build). A host's own tables in its
  `host.json` that the core doesn't read come through whole as `exports`, keyed by name.
  Manifold keeps its creatures' brains this way: their files, their memory kinds and
  the hooks each brain calls are all its own.
- **`HostBackend`** (`patina_backend`) is what the database builds through: the
  `bundle`, the `prelude`, the `dialect`, the `debug_section` name (`patina.debug` by
  default), `fill_names` for what lowering spells the host's things with, `saved_parts`
  for the state a host versions across releases, and `link`, which turns the lowered mod
  into what the host loads. `GenericBackend` implements it from the bundle alone.

Manifold's layer ([patina-manifold](https://github.com/Manifold-Game/patina-manifold))
is the full case: a dialect of its game rules and a backend of its own.

## What a data-only host can't do yet

Each of these the checker refuses where a script writes it, with its own code, so a
script that checks links:

- wait on any event without `guest.tasks`, on an event of another carrier's unit
  without `guest.instances` and `guest.tasks.signals`, or on another mod's event
  without `guest.mods.raise` and `guest.tasks.signals` (P0981);
- reach another mod's code without `guest.mods.call`, ask `if mod` of an optional
  dependency without `guest.mods.loaded`, or, without `guest.instances`, reach another
  carrier's unit (P0984);
- find every carrier of a unit without `guest.find.all`, or by distance without
  `guest.find.near`, find what offers a trait without `guest.mods.things`, or by
  distance without `guest.mods.near` (P0989);
- leave a dependency's trait's function to its default in a struct without
  `guest.mods.call-struct` (P0984);
- hear any event without `guest.mods.raise` and `hear` (P0984), or call a
  function of another mod that waits without `guest.tasks.signals` (P0980);
- draw random numbers without `guest.random` (P0982), or keep conserved amounts without
  `guest.ledger` (P0983);
- keep a unique value in a var between runs without `guest.ledger`, or a trait value
  in one at all (P0985);
- run an `upgrade` without `guest.persist` or `guest.instances.upgrade`, or, on a host
  whose store keeps only marked vars, in a unit that marks none (P0986: a running
  mod's vars are carried by name and widening alone, never through an upgrade);
- pause code without `guest.tasks`, or call a function that waits onto another
  carrier's unit, or one that starts a task or emits, without `guest.mods.call` and
  `guest.tasks.signals` (P0980, P0984), print without `guest.print` (P0988), or
  persist a var of a type the store can't keep: a task, a handle, a thing or a
  function, or, without `guest.ledger`, a unique value (P0987).

The generic backend fills these in the prelude it gives the checker
(`GenericBackend::limits`, `patina_sema::limits`); a front end that checks for it takes
the same (`Front::with_limits`). A struct or an enum goes across by its parts' names
wherever it is kept: in a var, a field, a list or a map.
