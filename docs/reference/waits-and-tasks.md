# Waits and tasks

Code that has to wait says so where it stands: `wait 7s`. Only that code pauses; the rest
of the program runs on, and nothing else runs between two of its lines, so there are no
races. There is no `async`: a function that waits is an ordinary function, and an
editor marks it.

## `wait`

| Form | Pauses until | Gives |
|---|---|---|
| `wait 7s`, `wait 500ms` | that much of the host's time has passed | nothing |
| `wait until condition` | the condition holds | nothing |
| `wait until condition, at_most: 2min` | the condition holds, or the time is up | `true` if it held |
| `wait first { arms }` | the first arm happens | the winning arm's value |
| `wait f()` (a call) | the function returns | its result |
| `wait opened`, `wait door.moved` | the event is raised | its values |

A wait is given a time, a condition, a call or an event (P0808). Time is the host's: it
counts in its own ticks, says how many make a second (`guest.tasks.rate`: the toy's
ten, Bevy's thousand) and passes the time when it resumes paused calls
([Writing a host](../hosts.md#paused-calls)). So `wait 1s` on the toy is ten ticks.
`wait 0s` pauses until the next resume.

`wait until c` checks `c` first and doesn't pause when it already holds; after that it
is checked at every resume. Nothing tells a host what `c` reads, so a call that waits
until polls: while it waits, a data-only host is told its paused calls are due at the
next resume (`wake(0)`), and resumes it each tick.

```patina
actor Ferry {
    let crossing = 3s
    var docked = true
    var aboard = 0

    on tick {
        aboard += 1
    }

    fn sail() {
        let full = wait until aboard >= 4, at_most: 2s
        docked = false
        wait crossing
        docked = true
        aboard = 0
        if !full {
            print("The ferry left half empty.")
        }
    }

    on start {
        sail()
    }
}
```

**Waiting for an event** pauses until the event is raised after the wait began, and
gives its values: nothing for an event with none, its one value, or a struct named
after the event with a field for each (`k.who`). The event is the unit's own (`wait
opened`), one of a unit it needs (`wait door.opened`), or one its host fires (`wait
knock`, the host's `surface.events`, [Events](events.md#host-events)). The run that
hears the event wakes the call, after the event's handlers; the call takes it at the
next resume. `at_most:` limits the wait: it gives an optional, `none` when the time ran
out first.

```patina
actor Door {
    event opened(by: int)

    fn greet() {
        let by = wait opened
        print("welcome, {by}")
        let next = wait opened, at_most: 2s
        print("then {next ?? -1}")
    }

    on start {
        start greet()
    }
}
```

On a data-only host a wait hears its own carrier's events and the host's: a wait for an
event of a unit on another carrier (`wait foe.Health.died`) is refused at the event
there (P0981), and so is any wait for an event on a host that resumes no paused calls.
Manifold's engine wakes those too; see its reference.

**Another mod's event** is waited for as the mod's own: of a unit it needs from a mod it
uses (`wait belt.carried`), or of that mod's unit on an entity value (`wait
d.Belt.carried`), alone or as an arm of `wait first`. The raising mod's run sends the
event on when it ends, as it tells the mods that hear it, and the host wakes the call in
a run of its own; so a wait hears what is sent after it began, including an event raised
by a call it made just before, in its own run. It needs a host that carries events
between mods and answers between runs (`guest.mods.raise`, `guest.tasks.signals`;
otherwise P0981), and a backend that builds it: the generic backend's do. Manifold's
builds it on its engine's own wake, which hands a dependency's `pub` raise to the
dependent's paused call as it does to its handlers; see its reference. A backend that
builds neither refuses it (P0820), where a handler hears the event instead.

```patina mod=belts id=belts
pub actor Belt {
    pub event carried(load: int)

    pub fn carry(load: int) {
        emit carried(load: load)
    }
}
```

```patina mod=lamps deps=belts
actor Lamp {
    needs belt: Belt
    var seen = 0

    fn watch() {
        let load = wait belt.carried
        seen += load
        let next = wait first {
            belt.carried => 1
            2s => 2
        }
        print("then {next}")
    }

    on start {
        start watch()
    }
}
```

## `wait first`

`wait first { … }` waits for whichever arm happens first (P0810 for none). An arm is
`until condition =>`, a time (`10s =>`), an event (`door.opened =>`), or a call to a function that waits
(`run() =>`), each followed by a value or a block (P0809). The winning arm gives the
value, as a `match` does; the others are cancelled, so their `defer`s run. An arm that
already holds when the wait is reached wins at once; ties go to the first arm listed.

```patina
actor Race {
    var won = 0

    fn slow() {
        wait 3s
    }

    fn quick() {
        wait 1s
    }

    fn go() {
        won = wait first {
            slow() => 1
            quick() => 2
            5s => 3
        }
        print("won {won} at {clock.now()}")
    }

    on start {
        start go()
    }
}
```

## Where a wait may stand

A wait stands on a line of its own: a statement, or the value of a `let`, an assignment
or a `return`; also at the top of an arm of a `match` or `wait first` that is itself such
a line (P0811). It can't be inside an operand, an argument, a condition, a loop's list, a
struct literal, a branch of an `if` used as a value, or the way out of a `??`.

These can't wait at all:

- a function that can fail (`fails E`, P0807), so its half-done state is never seen;
- a `defer` block (P0805);
- a closure (P0822), a struct's function or an extension's (P0815), a trait's function
  (P0818), or code that computes only;
- a started call's arguments (`start ring(count_bells())`), worked out before its task
  starts;
- a loop over a map, which might change while it waits (P0819);
- code holding a unique value: it must be put somewhere first (P0724);
- code on a side or in a handler form the host says can't pause (P0806).

## Calling a function that waits

A call to a function that waits makes the caller wait with it, as one task: if the task
is stopped, every function in it stops. That holds whoever's function it is: the unit's
own, a need's, another entity's unit's by its name (`bell.Bell.toll(3)`), or one called
through a handle (`if let b = e.Bell? { b.toll(3) }`, or a var that keeps one). So a
function whose one call that waits goes through a handle waits too: `start` takes it,
and the same places refuse it (a function that can fail, a `defer`). Calls that wait nest at most 32 deep; the call
that would make the 33rd fails the run at that call.

## `start` and `Task`

`start f()` runs a function that waits **alongside** the code that started it, and gives
a `Task`. Its first lines run when the host next resumes paused calls, never inside the
run that started it. Starting a function that doesn't wait is an error, since it would
be the same as calling it (P0813); so is starting one that can fail (P0812) or that isn't
a function of the mod (P0814).

A task belongs to the unit's copy it was started in. `task.cancel()` stops it at its
current wait; its `defer`s run. Keep a task in a `var` to stop it later.

```patina
enum Phase { waiting, playing }

actor Round {
    var phase = Phase.waiting
    var timer: Task? = none
    var ticks = 0

    on tick {
        match phase {
            .waiting => {
                phase = .playing
                timer = start run()
            }
            .playing => {
                if ticks >= 3 {
                    timer?.cancel()
                    phase = .waiting
                }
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
same way: its first lines run at the next resume, not inside the event's run. A timer
skips its runs while its last task is still going.

```patina
actor Alarm {
    on every 4t {
        print("set at {clock.now()}")
        wait 1s
        print("rings at {clock.now()}")
    }
}
```

## When a resume fails

A paused call runs in stretches: from its start to its first wait, then from one wait to
the next. A stretch that faults is undone. What happens next is the host's: Manifold
cancels the call and runs its `defer`s; on the generic backend the whole resume is
undone and the call stays paused where it was, so the Bevy host stops resuming that
entity and the toy ends the run.

## Paused calls through saves and edits

A paused call is kept with its unit's state, with the locals it still needs, and carries
on after a save and a load: on a host of instances in the bytes the host keeps for the
carrier, on a host of singletons in the module's own memory, carried out and back by the
world's `save-state` and `load-state` ([Writing a host](../hosts.md#paused-calls)).

```patina
actor Saver {
    var total = 0

    fn count(from: int) {
        var n = from
        while n < from + 3 {
            wait 0.5s
            n += 1
            total += n
        }
    }

    on start {
        start count(10)
    }
}
```

Each kept frame names its function, the place it paused and the shape of what it keeps.
A new build that no longer has that place drops the call when the state is loaded, so a
call never resumes into code that moved; the host is told the new wake. A build that
has it carries the call on from that wait in the new code: a change to what the call
prints after its wait shows at once. A function given a local, or a wait moved within
it, drops the calls paused in it, and the host can say which functions those are
(`patina_link::carry::paused_dropped`).

The vars go across by name, each on its own ([Items](items.md#state-var)): a var of the
same type keeps its value, an `int` made a `float` and a `T` made a `T?` keep theirs
widened, a var renamed `var left = 0 was stock` keeps the old name's, and any other
change of type starts the var again. A new var starts at its starting value, and one the
new build doesn't have is dropped. The toy shows both through a swap of a running mod's
code (its runner's `swap`, `conformance/core/swap_vars.pta` and `swap_paused.pta`); the
generic backend's hosts swap code the same way, its state saved from the old build and
loaded into the new ([Writing a host](../hosts.md#swapping-a-running-mods-code)).

A host's own engine may do more: Manifold lets a call whose wait moved finish on its old
code, and runs `on load` for a unit that lost one.
