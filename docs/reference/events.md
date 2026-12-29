# Events and handlers

There is one event concept: `event` declares one, `emit` raises it, and `on` reacts to it.
A host's events (Manifold's `use`, a Bevy script's `spawn`) are ordinary events its
prelude declares, and so are timers (`on every 2s`).

## Declaring and raising

`event opened` declares an event; `event hit(by: string, damage: int)` one with values.
`emit opened` raises it, and `emit hit("ada", damage: 5)` gives its values as a call's
arguments. `emit` names an event of its own unit (P0504). An event carries what a call
between mods carries: numbers, quantities, bools, strings, enums, a host's handles,
lists and maps of them, structs of them and any of them that may be missing; not `text`
or a unique value (P0511).

`emit` never runs handlers inside the emitting code. They run after the run that
emitted, each as a run of its own. A run that fails raises nothing: its events are
dropped with the rest of it.

An event reaches handlers in its own mod: the unit's own (`on opened`) and those of
units that need it (`on door.opened`). It reaches other mods only when it is a
`pub event`. An event a unit raises as a trait's (one the trait declares) also reaches
the handlers of it through the trait (`on Weighs.tipped`): in its own mod, and in every
other mod that hears it, when the trait is `pub` or a dependency's.

## Handlers

`on event { … }` or `on event(values) { … }` runs when the event happens.

- **Own events** are plain: `on opened`.
- **A needed unit's events** go through its name: `on door.opened`, with
  `needs door: Door`.
- **A trait's events** go through the trait: `on Weighs.tipped(w, by: int)` hears every
  unit that offers `Weighs` raise `tipped`, in any mod, and is given the thing that
  raised it first, written without a type ([Traits](items.md#traits)).
- **A host's events** are named as its prelude declares them, and a kind hears those
  its profile lets it ([A host's words](host-words.md#kinds)).

A handler's values are matched by position; their names are the handler's own. A
handler names no more values than its event gives (P0502), each of the type the event
gives (P0503), or a narrower one: on a host with handles, `on use(by: Player)` runs only
when the value is a player. A handler has no `where`: a condition on values is its first
line (`if … { return }`). A unit handles one event once (P0403), and a function can't be
named like an event its unit handles (P0416).

```patina
actor Door {
    var opens = 0
    event opened(by: int)
    event closed

    pub fn open() -> int {
        opens += 1
        emit opened(by: 7)
        print("door: open called")      // printed before any handler runs
        return opens
    }

    on start {
        open()
    }

    on opened(by: int) {
        print("door heard opened by {by}")
        emit closed
    }
}

actor Bell {
    needs door: Door

    on door.opened(by: int) {
        print("bell rings for {by}")
    }

    on door.closed {
        print("bell: closed")
    }
}
```

A handler can't fail, and a handler whose code waits runs that code as a task its event
starts ([Waits and tasks](waits-and-tasks.md)).

## When handlers run

What a run raises is heard after the run, in the order it was raised, by every handler
of the event, each in a run of its own. What a handler raises joins the end of the
queue. Above, the door's `open` prints first; then the door's handler and the bell's
hear `opened`, in that order; then the bell hears `closed`, which the door's handler
raised. Handlers never run nested inside one another.

A handler that faults undoes its own run alone: what raised the event is kept, and the
event's other handlers still run.

## `on start`

`on start { … }` runs once for each copy of a unit: on a host of singletons, when the
host starts the program; on a host of instances, when the unit is attached to its
carrier. It is given nothing. It is the core's form: every kind that runs code may have
one. It is a timer that runs once, and timers written alike are each their own (below),
so a unit with two `on start` handlers runs both, in the order written.

## Timers

`on every interval { … }` runs its code on a repeating timer for as long as the unit's
copy exists.

- The interval is a `time` (`on every 2s`), or a count of the host's ticks when the host
  declares a tick unit (the toy's `on every 4t`). It may come from settings:
  `on every 1 / fire_rate` (one over a rate is a time).
- A timer is named by its interval as written, and which one when two are written
  alike: an edit to its body keeps its time; rewriting the interval makes a new timer.
  Two timers written alike are two timers, and both run.
- A run that fails is undone; the timer runs again a whole interval later.
- A timer whose code waits runs it as a task; while the task waits, the timer's runs are
  skipped.
- When a timer is due is the host's: the core works out the interval's length and puts
  it in the unit's description, and a host that steps in ticks runs the timer every
  whole count of ticks nearest it, at least one. The toy steps 10 times a second, so
  `on every 4t` runs every fourth tick and `on every 1s` every tenth.

A host may declare **handler forms**, timers the core runs itself under a word of the
host's: the toy's and Manifold's `on tick` is a timer of one tick, Bevy's `on update`
the same under Bevy's word ([A host's words](host-words.md#handler-forms)).

```patina
actor Bells {
    let rate = 2/s
    var rung = 0
    var ticks = 0

    on every 2t {
        rung += 1
        print("ding at {clock.now()} ({rung})")
    }

    on every 1 / rate {
        print("half a second")
    }

    on tick {
        ticks += 1
    }
}
```

## Host events

A host declares the events its scripts hear in its prelude, and its kinds in the
profile say which of them each kind hears. A Bevy script hears `on spawn`; Manifold's
components hear `on use(by: Player)`. A host's own trigger families add shapes of their
own (Manifold's `on request sell(…)`).

A host built on data alone may also declare, in its profile's `surface.events`, events
it fires itself, each with the values it carries: the toy's `knock(times: int, who:
string)`. A handler hears one like any event, and a paused call may wait for it (`wait
knock`, [Waits and tasks](waits-and-tasks.md#wait)). The host fires one through its
`fire` export with the values as bytes ([Writing a host](../hosts.md#events-the-host-fires)).
Handlers of a fired event run as handlers of a raise do: in the mod's order, each in a
run of its own, before what they raise.

```patina
actor Porch {
    var knocks = 0

    on knock(times: int, who: string) {
        knocks += times
        print("{who} knocks {times} times")
    }
}
```
