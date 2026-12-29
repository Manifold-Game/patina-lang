# Events

Events are how one piece of code tells others that something happened. In this chapter you
declare events, raise them with `emit` and react to them with `on`. You also run code on a
timer and hear the events your host fires.

## One idea: declare, emit, react

Patina has one event concept, built from three words:

- `event opened` declares an event a unit can raise.
- `emit opened` raises it.
- `on opened { … }` is a **handler**: code that runs when the event happens.

Timers (`on every 2s`), the start of a unit (`on start`) and a host's own events (the
toy's `knock`, Manifold's `use`) are handlers too. Once you know how one handler runs, you
know how they all run.

```patina
actor Door {
    var opens = 0
    event opened(by: string)
    event closed

    fn open(who: string) {
        opens += 1
        emit opened(by: who)
        print("door: open called")
    }

    on start {
        open("ada")
        print("door: start ends")
    }

    on opened(by: string) {
        print("door heard opened by {by}")
        emit closed
    }
}

actor Bell {
    needs door: Door

    on door.opened(by: string) {
        print("bell rings for {by}")
    }

    on door.closed {
        print("bell: closed")
    }
}
```

Run on the toy host, it prints:

```text
door: open called
door: start ends
door heard opened by ada
bell rings for ada
bell: closed
```

- An event is declared inside a unit, next to its vars and functions.
- `emit` names an event of its own unit. The bell can hear the door's events, but only
  the door raises them.
- The bell reaches the door through `needs door: Door` and hears its events as
  `on door.opened`. The [Units and state](units-and-state.md) chapter covers `needs`.

## Handlers run after the run that raised them

Look at the order of the output. `emit opened` doesn't run any handler. The door's `open`
goes on and prints, and `on start` finishes. Only then do the handlers run.

The rule: what a run raises is heard after that run ends. A **run** is one piece of work
the host starts, such as a handler, a timer or a call into the mod. The
[Failure](failure.md#the-run-is-the-unit-of-work) chapter says more about runs.

When the run ends, its events are heard in the order they were raised:

1. Every handler of the first event runs, each as a run of its own.
2. Then every handler of the next event, and so on.
3. An event a handler raises joins the end of the queue. Here the door's handler raised
   `closed`, so the bell hears it last.

Handlers never run nested inside one another.

This differs from GDScript signals and C# events, where `emit` calls each listener at
once, in the middle of your function. Patina waits for two reasons
([Design decisions](../decisions.md#events-and-functions)):

- No handler sees another run half done. The code that raised the event has finished its
  work before anyone reacts.
- A run that fails is undone, and its events are dropped with the rest of it. A handler
  never reacts to something that didn't happen. [Failure](failure.md#what-a-failed-run-leaves-behind)
  shows this.

It works the other way too. A handler that faults undoes its own run and nothing else:
what raised the event stands, and the event's other handlers still hear it. A bug in one
mod's handler can't break the mod it listens to.

## Events with values

An event can carry values. Declare them like a function's parameters, and give them in
`emit` like a call's arguments.

```patina
enum Team { red, blue }
struct Goal { team: Team, minute: int }

actor Pitch {
    event scored(goal: Goal, by: string)

    on start {
        emit scored(Goal(team: .red, minute: 12), by: "ada")
        emit scored(Goal(team: .blue, minute: 30), by: "bo")
    }
}

actor Scoreboard {
    needs pitch: Pitch
    var red = 0

    on pitch.scored(goal: Goal) {
        if goal.team != .red { return }
        red += 1
        print("red scores at minute {goal.minute}")
    }
}

actor Commentator {
    needs pitch: Pitch

    on pitch.scored(g: Goal, scorer: string) {
        print("{scorer} scores for {g.team}!")
    }
}
```

It prints:

```text
red scores at minute 12
ada scores for Red!
bo scores for Blue!
```

- A handler's values match the event's **by position**. The names are the handler's own:
  the commentator calls them `g` and `scorer`.
- A handler may name fewer values than the event gives. The scoreboard takes only the
  goal.
- It may not name more (P0502), and each value has the event's type (P0503).

An event carries plain data. That means numbers, quantities, bools, strings, enums and a
host's handles. It also means structs, lists and maps of those, and any of them that may
be missing. An event can't carry a `text` (P0511), the type for words shown to players.
It can't carry a [unique value](unique-values.md) either. Every handler hears an event,
and a unique value is in one place at a time.

```patina fails=P0511
actor Herald {
    event announced(words: text)
}
```

## Filtering inside the handler

A handler has no `where` clause. To react to some values and not others, make the
handler's first line a check that returns. The scoreboard's first line is
`if goal.team != .red { return }`.

There is one more filter, by type. On a host with handles, a handler can name a narrower
type than the event gives. Manifold's `on use(by: Player)` runs only when a player did the
using. A unit may also have a handler for the wider type beside it. Then only the most
specific handler that fits runs, and the wider one takes everything else.

Type is the only filter a handler's signature holds. Value checks stay in the body, so
which handler runs depends on types alone, never on a condition.

## One handler per event

A unit has one handler for each event. On a host with handles, it may have one for each
type filter instead. A second handler for the same event with the same filter could never
run, so it is an error (P0403):

```patina fails=P0403
actor Door {
    event opened

    on opened {
        print("one")
    }

    on opened {
        print("two")
    }
}
```

Put both pieces of work in one handler, or in two functions it calls. Different units may
each have their own handler for an event, as the scoreboard and the commentator do.

A unit raises only its own events. Raising another unit's event is P0504: the
compiler reports that `Prankster` has no event `opened`.

```patina fails=P0504
actor Door {
    event opened
}

actor Prankster {
    needs door: Door

    on start {
        emit opened
    }
}
```

To make another unit raise an event, call one of its functions that emits it.

## Who hears an event

| Where the handler is | How it names the event | What it needs |
|---|---|---|
| The unit that declares it | `on opened` | nothing |
| Another unit in the same mod | `on door.opened` | `needs door: Door` |
| A unit in another mod | `on door.opened` | a `pub` unit and a `pub event`, and a dependency on that mod |
| Any unit, for a trait's event | `on Weighs.tipped(w, by: int)` | the trait: your mod's, or a `pub trait` of a mod you depend on |

Across mods only `pub` things exist, so a private event stays inside its mod. A trait's
event is heard from every unit that offers the trait, and its handler is given the
thing that raised it first ([Traits](traits.md#events-on-a-trait)). The
[Mods](mods.md) chapter covers dependencies.

## Running code at the start: `on start`

`on start { … }` runs once for each copy of a unit. On the toy, which has one copy of each
actor, that is when the program starts. On a host where scripts are attached to entities,
it runs when the unit is attached.

`on start` is given nothing. A unit may have two `on start` handlers; both run, in the
order written.

## Timers: `on every`

`on every interval { … }` runs its code again and again, for as long as the unit exists.

```patina
actor Lamp {
    let blink_rate = 5/s
    var blinks = 0

    on start {
        print("lit at tick {clock.now()}")
    }

    on every 1 / blink_rate {
        blinks += 1
    }

    on every 3t {
        print("tick {clock.now()}: {blinks} blinks so far")
    }
}
```

Run for six ticks, it prints:

```text
lit at tick 0
tick 3: 1 blinks so far
tick 6: 3 blinks so far
```

- The interval is a `time` (`2s`, `200ms`) or a count of the host's ticks (`3t` on the
  toy). One over a rate is a time: `1 / blink_rate` is 0.2 seconds.
- The interval may come from a setting, such as `blink_rate`.
- The host decides when a timer is due. The toy steps 10 times a second, so 0.2 seconds
  is every second tick.
- Two timers with the same interval are two timers, and both run.

Timers keep their place when you edit code. A timer is named by its interval as written.
Change its body and save, and it keeps its time. Rewrite the interval and it becomes a new
timer.

Many hosts give a **handler form**, a timer under a word of the host's. The toy and
Manifold have `on tick`, a timer of one tick; Bevy's is `on update`. See
[Hosts](hosts.md).

## Host events

A host fires events of its own, and your handlers hear them like any other event. The toy
fires `knock(times: int, who: string)`:

```patina
actor Porch {
    var knocks = 0

    on knock(times: int, who: string) {
        knocks += times
        print("{who} knocks {times} times at tick {clock.now()}")
    }
}
```

With `patina run … --ticks 5 --fire "2 knock 3 ada" --fire "5 knock 1 bo"`, it prints:

```text
ada knocks 3 times at tick 2
bo knocks 1 times at tick 5
```

You don't declare a host's events: the host's prelude or profile does. Each host has its
own. A Bevy script hears `on spawn`, and a Manifold component hears `on use(by: Player)`.
The [Hosts](hosts.md) chapter lists where to find them, and Manifold's events are in its
[documentation](https://docs.manifold.quest/).

## Handlers that wait

A handler can pause with `wait`. Its code then runs as a task that the event starts. Its
first lines run in a run of their own, when the host next resumes paused code. A timer
whose last task is still waiting skips its runs until that task ends.

A handler can't fail. It handles failures itself, as [Failure](failure.md#handlers-cant-fail)
shows. Paused code is the subject of [Waits and tasks](waits-and-tasks.md), which also
shows how to wait for an event (`wait door.opened`).

## In the reference

- [Events and handlers](../reference/events.md): declaring, raising, handlers, timers
  and host events, in full.
- [Statements: `emit`](../reference/statements.md#emit)
- [Waits and tasks](../reference/waits-and-tasks.md): handlers and timers that wait,
  and `wait` for an event.
- [A host's words](../reference/host-words.md): handler forms and which events each kind
  hears.
- [Errors P0501 to P0514](../reference/errors/p05.md), and
  [P0403](../reference/errors/p04a.md#p0403-a-unit-handles-the-same-event-twice).
