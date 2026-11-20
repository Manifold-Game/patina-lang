# Waits and tasks

Code that has to wait says so where it stands: `wait 7s`. Only that code pauses; the rest
of the world runs on, and nothing else runs between two of its lines, so there are no
races. There is no `async`: a function that waits is an ordinary function, and the
studio marks it.

## `wait`

| Form | Pauses until | Gives |
|---|---|---|
| `wait 7s`, `wait 20t` | that much play time has passed | nothing |
| `wait until condition` | the condition holds | nothing |
| `wait until condition, at_most: 2min` | the condition holds, or the time is up | `true` if it held |
| `wait first { arms }` | the first arm happens | the winning arm's value |
| `wait f()` (a call) | the function returns | its result |

Waits count play time: they stop while the game is paused, the server is off, or a
development session holds the world. `t` counts ticks. `wait 0s` pauses for one round of
the task system, so other tasks run before the code goes on; a `0s` arm of a
`wait first`, by contrast, already holds when the race starts, and wins at once.

`wait until c` checks `c` first and doesn't pause when it already holds. It is checked
again once a tick at a fixed point in the tick.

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

**Not built yet:** waiting for an entity's event (`wait mover.arrived`, which gives the
event's values or `none` if the thing goes away), and so event arms of `wait first`.
`wait until` is checked every tick rather than only when what it reads changes.

## `wait first`

`wait first { … }` waits for whichever arm happens first. An arm is `until condition =>`,
a time (`10s =>`), or a call to a function that waits (`run() =>`), each followed by a
value or a block. The winning arm gives the value, as a `match` does; the others are
cancelled, so their `defer`s run. An arm that already holds when the wait is reached wins
at once, and costs no tick; ties go to the first arm listed.

```patina
component Duel {
    var hits = 0
    var winner = 0

    on use(by: Player) {
        let result = wait first {
            until hits >= 3 => 1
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
- predicted and client code;
- code holding a unique value: a wait ends the run, so a coin or stack the run holds
  must be put somewhere first.

## Calling a function that waits

A call to a function that waits makes the caller wait with it, as one task: if the task
is stopped, every function in it stops. The function must be the component's own, or a
`needs` component's on the same entity: a waiting function of a component on another
entity, or of another mod, can't be called yet. Calls that wait nest at most 32 deep; the call
that would make the 33rd fails the run at that call.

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
