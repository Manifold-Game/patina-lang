# Events and handlers

There is one event concept: `event` declares one, `emit` raises it, and `on` reacts to it.
The engine's events (`use`, `touch`, `player_joined`) are ordinary events, and so are
timers (`on every 2s`).

## Declaring and raising

`event opened` declares an event; `event hit(by: Entity, damage: int)` one with values.
`emit opened` raises it, and `emit hit(foe, damage: 5)` gives its values as a call's
arguments.

`emit` never runs handlers inside the emitting code. They run after the run that
emitted, later in the same tick or in the next, each as a run of its own. A run that
fails raises nothing: its events are dropped with the rest of it.

An event reaches handlers in its own mod: the component's own (`on opened`) and those of
components that need it (`on hinge.opened`). It reaches other mods only when it is a
`pub event`. An event's values are capped by the engine at 4,096 bytes, and one mod's
raises in one tick at 4,096 events and 1 MiB.

## Handlers

`on event { … }` or `on event(values) { … }` runs when the event happens.

- **Own events** are plain: `on use`, `on touch`, `on opened`.
- **A needed component's events** go through its name: `on hinge.opened`. So do the
  engine's events of a part it needs: `on brain.activity_changed` with
  `needs brain: Brain`, `on mover.arrived` with `needs mover: PathFollower`.
- **A placed thing's events** go through the setting that points at it:
  `on start_button.pressed`.

A handler's values are matched by position; their names are the handler's own. On an
engine event, a type on one filters: `on use(by: Player)` runs only when a player used
the thing, and `on touch(other: Player with Purse)` only for players carrying a `Purse`.
A mod's own events give their declared types, and a narrower type there is an error. When several
handlers of a component hear one event, the most specific runs, and none runs if none
fits. A handler has no `where`: a condition on values is its first line
(`if … { return }`).

```patina
component Hinge {
    var open = false
    event opened
    event closed

    pub fn toggle() {
        open = !open
        if open { emit opened } else { emit closed }
    }
}

component Porch {
    needs hinge: Hinge
    var visitors = 0

    on use(by: Player) {
        hinge.toggle()
    }

    on hinge.opened {
        visitors += 1
    }
}
```

A handler can't fail, and a handler whose code waits runs that code as a task its event
starts ([Waits and tasks](waits-and-tasks.md)). A function can't be named like an event
its component handles.

## The engine's events

The host's prelude lists every event with its values. The common ones:

| Event | Heard by | Values |
|---|---|---|
| `use` | a component on the thing used | `(user: Entity)` |
| `touch` | a component on the thing touched | `(other: Entity)` |
| `player_joined`, `player_left` | a world's components | `(player: Player)` |
| `player_entered_realm` | a realm's components | `(player: Player)` |
| `team_joined`, `team_left` | the realm's components | `(team: Team, player: Player)` |
| `given` | a creature given a stack | `(stack: ItemStack, by: Entity)` |
| `picked_up`, `killed` | the picker, the killer | |
| `press`, `release` | components on the presser's body | `(@action)`, `(@action, held: time)` |
| `placed`, `broken` | a block's code, for its own cell | `(by: Player?)` |
| `neighbour_changed` | a block's code, for a cell a face away | `(at: BlockPos, was: Block, now: Block, by: Player?)` |
| `brain.activity_changed` | a component that `needs brain: Brain` | `(from: Activity?, to: Activity?)` |
| `brain.target_changed` | a component that `needs brain: Brain` | `(from: Entity?, to: Entity?)` |
| `mover.arrived` | a component that `needs mover: PathFollower` | none |
| `dawn`, `dusk` | a world's components | none |
| `settings_changed` | a component whose settings changed | `(why: SettingsChange)` |
| `load` | a component that lost a paused call | none |
| `frame` | a client component, each frame | `(dt: time)` |

A handler of a block's or a brain's event names as many of its values as it wants, in
order: `on placed` and `on placed(by: Player?)` both hear a block placed. These events'
values are provisional ([Components and data](components-and-data.md#blocks),
[creatures](components-and-data.md#creatures)).

## Timers

`on every interval { … }` runs its code on a repeating timer for as long as the component
exists. `on tick { … }` is a timer of one tick.

- The interval is a `time`, and may come from settings: `on every 1 / fire_rate` (one over
  a rate is a time). It is read once each run, before the code, so a changed setting is
  felt at the next run.
- An interval that isn't a time above zero means the code doesn't run; a warning says so
  where the interval is written, and the timer looks again a second later.
- Each timer's first run lands at a seeded point in its first interval, so things built
  together don't fire together.
- A run that fails is undone; the timer runs again a whole interval later.
- A timer whose code waits runs it as a task; while the task waits, the timer's runs are
  skipped.
- A timer is named by its interval as written: a live edit of its body keeps its time;
  rewriting the interval makes a new timer.

```patina
component Beacon {
    let pulse_rate = 2/min
    var pulses = 0
    var ticks = 0

    on every 1 / pulse_rate {
        pulses += 1
    }

    on tick {
        ticks += 1
    }
}
```

A block's timers also take a random form: `on every ~8min` (a chance on every tick
averaging that interval), `on every 20t, chance: 0.05`, and `on every 6min..10min`
([Components and data](components-and-data.md#blocks)).

## Time of day

`on dawn` and `on dusk` are heard by a world's components only (components listed as
world components in the experience's data).

## Settings changing

`on settings_changed(why: SettingsChange)` runs when a setting of a placed thing changed
while the game runs: `.edited` (tuned in the studio or the console), `.reset`,
`.new_default` (a release or a live edit gave a new default to a thing nobody tuned), or
`.cleared` (the placed thing a setting pointed at was destroyed). Code reads the new
values next time anyway; the handler is for work that follows from them. Handing only
`why`, not which settings, is provisional.

## Requests

A player's screen and client code reach the server only through requests:
`on request name(player: Player, values…) { … }`. The engine fills in `player` with the
real sender, drops values of the wrong type, limits how often each player sends, and
delivers a request to an entity's component only within that entity's use range, or
while a screen the server opened on it is open for the sender. A request's sender with
no written type is a `Player`; a `string` a request carries is at most 256 bytes. A
request returns nothing: answers go back through `tell` or synced state. A `pub fn` is
never reachable from a screen.

```patina
component Shop {
    let price = 5
    sync var sold = 0

    on request buy(player: Player, count: int) {
        if count < 1 || count > 10 { return }
        sold += count
        player.tell("Bought {count}.")
    }
}
```

## Input

Input actions are declared in data (key, kind, default bindings) and named like assets.
`on press(@game:grapple)` and `on release(@game:grapple, held: time)` run on the server,
for components on the body of the player who pressed, a tick after the press.
`entity.input.held(…)` and `entity.input.value(…)` read an action's state.

### Predicted handlers

`predicted on press(…)`, `predicted on release(…)` and `predicted on entity.motion.ended`
also run on the presser's own machine on the same input tick, so the player sees the
result at once; if the server's answer differs, the presser's copy is undone. Predicted
code reads only what the player's machine has (its own body and aim, settings, synced
vars, loaded blocks) and changes only what the engine can predict and undo (its
component's synced vars, cooldowns, motions and cues on its own body). Anything else goes
in `server { … }`, which the player's machine skips. Predicted code can't wait, and
`random` in it is seeded the same on both machines.

```patina
component Dash {
    let reach = 20m
    sync var dashes = 0

    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: reach, hits: .blocks) ?? return
        dashes += 1
        server {
            play_sound(@game:hook_thunk)
        }
    }
}
```

### Client code

A `client component` runs on every machine that can see its entity, and changes only how
things look there: it draws for the frame in `on frame(dt: time)`, plays local sounds and
effects, and keeps vars of its own, which are never synced or saved. It reads its
settings, the synced vars of what it needs, `entity`, `dt` and `me`, and asks the server
with a request.

## Synced and public events

`sync event x` and `sync(owner) event x` also reach players' machines, where a client
component hears them; they carry plain values only (no entity or player), and a client
handler of one can't draw. `pub event x` reaches handlers in other mods that depend on
this one ([Mods and dependencies](mods.md)).
