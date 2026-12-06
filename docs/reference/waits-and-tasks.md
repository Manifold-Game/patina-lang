# Waits and tasks

Code that has to wait says so where it stands: `wait 7s`. Only that code pauses; the rest
of the world runs on, and nothing else runs between two of its lines, so there are no
races. There is no `async`: a function that waits is an ordinary function, and the
studio marks it.

## `wait`

| Form | Pauses until | Gives |
|---|---|---|
| `wait 7s`, `wait 500ms` | that much play time has passed | nothing |
| `wait until condition` | the condition holds | nothing |
| `wait until condition, at_most: 2min` | the condition holds, or the time is up | `true` if it held |
| `wait opened`, `wait door.moved` | the event is raised | its values |
| `wait door.moved, at_most: 5s` | the event is raised, or the time is up | its values, or `none` |
| `wait first { arms }` | the first arm happens | the winning arm's value |
| `wait f()` (a call) | the function returns | its result |
| `wait world.fill(area, with: @kind)` | the fill is done | the count of cells changed, or its failure |

Waits count play time: they stop while the game is paused, the server is off, or a
development session holds the world. `t` counts ticks. `wait 0s` pauses for one round of
the task system, so other tasks run before the code goes on; a `0s` arm of a
`wait first`, by contrast, already holds when the race starts, and wins at once.

`wait until c` checks `c` first and doesn't pause when it already holds. When `c` reads
only its component's own vars and settings (with locals, parameters and constants, which
can't change while it waits), it is checked again only when one of those vars changes. A
var's change counts for every var saved with it, so a wait over `aboard` may also wake,
look again and pause again when a var kept beside it changes. Any other read (a call, the
clock, the world, another entity, a block, data, an amount or an item stack) makes `c`
checked once a tick at a fixed point in the tick, as is a `c` that reads nothing that can
change, and every `wait until` in a race. Against an engine without
`task_watch_same_tick`, every `wait until` is checked once a tick.

```patina
component Ferry {
    let crossing = 30s
    sync var docked = true
    var aboard = 0

    on use(by: Player) {
        aboard += 1
        if aboard == 1 {
            sail()
        }
    }

    fn sail() {
        let full = wait until aboard >= 4, at_most: 20s
        docked = false
        wait crossing
        docked = true
        aboard = 0
        if !full {
            world.tell("The ferry left half empty.")
        }
    }
}
```

## Waiting for an event

`wait e` pauses until the event `e` is raised, and gives its values: one value as itself,
several as a struct of the event's named values (`m.by`), nothing for an event with none.
It waits for:

- the component's own event: `wait opened`;
- a needed component's: `wait door.moved`;
- a component's event on an entity value: `wait foe.Door.opened`, where
  `foe: Entity with Door`;
- a needed `PathFollower`'s `arrived`: `wait mover.arrived`.

On an entity value the wait gives an optional, `none` when the entity goes away first.
With `at_most:` it gives `none` when the time runs out. For an event with no values,
either gives a `bool`: `true` if the event came. An event raised before the wait began
isn't seen.

```patina
component Door {
    sync var opens = 0
    event opened
    event moved(by: int, to: string)

    on use(by: Player) {
        opens += 1
        emit opened
        emit moved(by: 1, to: "up")
    }
}

component Porter {
    needs door: Door
    var lifted = 0
    var late = false

    fn carry() {
        let m = wait door.moved
        lifted += m.by
        let came = wait door.opened, at_most: 30s
        late = !came
    }
}
```

Waiting for another mod's component's events, for a placed thing's event
(`wait listing.bought`), for a host event other than `PathFollower.arrived`, or from a
block's code is refused (P0820): a handler hears each (`on listing.bought`), and a task
that needs one waits `until` a var the handler sets. A brain's
task can't wait for an event (P0492). A mod that waits for an event needs an engine with `task_event_waits`, or it
doesn't build.

## `wait first`

`wait first { … }` waits for whichever arm happens first. An arm is `until condition =>`,
a time (`10s =>`), an event (`yielded =>`, `door.opened =>`), or a call to a function
that waits (`run() =>`), each followed by a value or a block. The winning arm gives the
value, as a `match` does; the others are cancelled, so their `defer`s run. An arm that
already holds when the wait is reached wins at once, and costs no tick; ties go to the
first arm listed. An event arm wins when its event comes, and hands the arm none of the
event's values: `let m = wait door.moved` reads them. A race over a call
that waits for an event is looked at every tick.

```patina
component Duel {
    var hits = 0
    var winner = 0
    event yielded

    on use(by: Player) {
        let result = wait first {
            until hits >= 3 => 1
            yielded => 3
            30s => 2
        }
        winner = result
    }
}
```

## Where a wait may stand

A wait stands on a line of its own: a statement, or the value of a `let`, an assignment
or a `return`; also at the top of an arm of a `match` or `wait first` that is itself such
a line. It can't be inside an operand, an argument, a condition, a loop's list, a
struct literal, a branch of an `if` used as a value, or the way out of a `??`.

These can't wait at all:

- a function that can fail (`fails E`), so its half-done state is never seen;
- a `defer` block;
- a closure, a struct's function, a trait's function, or code that computes only;
- a started call's arguments (`start ring(count_ropes())`), worked out before its task
  starts;
- predicted, client and editor code, and a block's timer (not built yet);
- code holding a unique value: a wait ends the run, so a coin or stack the run holds
  must be put somewhere first.

## Calling a function that waits

A call to a function that waits makes the caller wait with it, as one task: if the task
is stopped, every function in it stops. The function must be the component's own, or a
`needs` component's on the same entity: a waiting function of a component on another
entity, or of another mod, can't be called yet. Calls that wait nest at most 32 deep; the call
that would make the 33rd fails the run at that call. In a mod that edits the world or calls
another mod's functions, a task a player caused keeps that player as one of the 32, so its
calls nest at most 31 deep. Calling the mod's own components on other entities is not
calling another mod.

## `start` and `Task`

`start f()` runs a function that waits **alongside** the code that started it, and gives
a `Task`. Its first lines run when the task system next runs, in the same tick or the
next, in a run of their own. Starting a function that doesn't wait is an error, since
it would be the same as calling it.

A task belongs to the component it was started in, on that entity: it stops when the
component or the entity goes away. `task.cancel()` stops it at its current wait; its
`defer`s run. Keep a task in a `var` to stop it later.

```patina
enum Phase { waiting, playing }

component Round {
    sync var phase = Phase.waiting
    var timer: Task? = none
    var ticks = 0

    on use(by: Player) {
        match phase {
            .waiting => {
                phase = .playing
                timer = start run()
            }
            .playing => {
                timer?.cancel()
                phase = .waiting
            }
        }
    }

    fn run() {
        defer { phase = .waiting }
        while phase == .playing {
            wait 1s
            ticks += 1
        }
    }
}
```

A handler or a timer whose code waits runs that code as a task its event starts, in the
same way: its first lines run in the task system, not inside the event's run.

A task started in a run a player caused (a use, a request, or a call one of those
started) keeps that player: its edits (`world.set_block`, a fill) act as them, however
many waits later, as the run's own would, so a script can't make an edit for them that
they couldn't make. A player who has left by then is asked for by no connection, and the
engine refuses the edit. A task a timer's run starts edits as the mod.

## When a resume fails

A paused call runs in stretches: from its start to its first wait, then from one wait to
the next. When a stretch fails or runs out of fuel, it is undone back to where it began,
and the call is cancelled there: it runs once more, on a fresh grant of fuel, only to
stop. The `defer`s it had reached run, innermost function first, and the call ends. That last run comes in the same tick, unless
the mod's task system has already run again eight times in that tick for failures; then
it comes in the next. If the last run fails too, the call is dropped without the rest of
its `defer`s, and the problem says the call is gone. Other paused calls of the same
function go on.

```patina warns=P0890
component Kiln {
    let turns = 1000
    sync var firing = false
    sync var fired = 0

    on use(by: Player) {
        firing = true
        defer { firing = false }
        wait 10s
        var n = 0
        while n < turns {
            n += 1
        }
        fired += 1
    }
}
```

If `turns` is set so high that the loop runs out of fuel, `fired` stays as it was, and
the cancelled call's `defer` puts `firing` back to `false`. The loop never waits, so the
build warns about it (P0890).

## Paused calls through saves and edits

A paused call is saved with the world, with the locals it still needs, and carries on
after a load. A reference it keeps is saved as the thing's lasting id: when it is used
after the wait and the thing is gone, the run fails at that line (a message to an
offline player does nothing).

An edit to a script keeps paused calls going where it can:

- an edit that leaves a function's waits and kept locals alone carries its paused calls
  on in the new code;
- an edit that changes where a function waits, or what it keeps, lets the calls paused
  in it finish on the old code; once they are past it, they carry on in the new;
- in a release, a call whose wait changed is dropped, and the component's `on load`
  runs.

A wait is named by what it says (`wait 7s`, the call it waits for), so edits elsewhere
keep it. Changing what a wait says, or adding or removing a wait that says the same
thing as another in its function, is an edit to that wait.

### Away, then back

A paused call waits with the thing it belongs to. While that thing is away (its chunk
unloaded, its player offline, its mod not running), nothing of it runs and play time goes
on. Going away stops nothing, so no `defer` runs. When the thing is back after the call's
time has passed, the call wakes once, at the first tick it is back. It doesn't catch up,
and its next wait counts from then. An event raised while it was away isn't seen: the
call goes on waiting.

In a `wait first` that wakes late, every time arm whose time has passed has happened, and
the first written of them wins, not the one that was due first. A timer (`on every`)
doesn't catch up either: back after its time, it runs at its next place in its interval,
never twice to make up.

```patina
component Oven {
    sync var loaves = 0
    sync var burnt = false

    on use(by: Player) {
        while loaves < 12 {
            wait 5min
            loaves += 1
        }
    }

    pub fn tend() {
        let late = wait first {
            30min => true
            5min  => false
        }
        burnt = late
    }
}
```

An oven away for an hour bakes one loaf when it's back, not twelve. A `tend` that wakes
late finds both arms' times passed, and the first written wins: `burnt` is `true`.

### `on load`

`on load { … }` runs on a component that lost a paused call: a reload or a release
changed where the call waited, so it could not carry on. It runs once per component that
lost calls, before that tick's paused calls resume, and is handed nothing; the
component's vars say what was going on.

```patina
enum Phase { idle, running }

component Mill {
    var phase = Phase.idle
    var turns = 0
    var job: Task? = none

    on use(by: Player) {
        if phase == .idle {
            phase = .running
            job = start grind()
        }
    }

    on load {
        if phase == .running {
            job = start grind()
        }
    }

    fn grind() {
        while turns < 10 {
            wait 5s
            turns += 1
        }
        phase = .idle
    }
}
```
