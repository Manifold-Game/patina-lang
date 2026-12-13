# Waits and tasks

This chapter shows how to make code pause: for a time, until something holds, or until
an event happens. You will run paused code side by side as tasks and stop it. You will
also learn what happens to paused code when the game saves or you edit a script.

## Pausing with `wait`

`wait` pauses the code it stands in until the time has passed:

```patina
actor Kettle {
    var boiled = 0

    fn boil() {
        print("on at tick {clock.now()}")
        wait 1s
        print("warm at tick {clock.now()}")
        wait 0.5s
        boiled += 1
        print("boiled at tick {clock.now()}")
    }

    on start {
        boil()
    }

    on every 5t {
        print("tick {clock.now()}: boiled {boiled}")
    }
}
```

Run for 20 ticks, the toy prints:

```text
on at tick 0
tick 5: boiled 0
tick 10: boiled 0
warm at tick 10
tick 15: boiled 0
boiled at tick 15
tick 20: boiled 1
```

- Only `boil` pauses. The timer keeps running every five ticks while the kettle heats.
- There is no `async` keyword. A function that waits is an ordinary function; an editor
  marks it for you.
- Time is the host's. The toy steps ten ticks a second, so `wait 1s` is ten ticks. Bevy
  counts milliseconds, and Manifold counts play time, which stops while the game is
  paused.
- Durations take a unit: `500ms`, `2s`, `2min`. `wait 0s` pauses until the host next
  resumes paused code.

Nothing else runs between two lines of your code. Other code runs before yours starts,
after it ends, or while it is paused at a `wait`. So two pieces of code never change the
same var at the same moment, and you don't need locks.

Patina has no way to schedule a callback for later, such as `after(7s, then: f)`. The
compiler refuses that with P0861. You write the wait where the code stands, and the
lines after it are what happens next. A sequence reads top to bottom, as a story does.

## Calling a function that waits

A call to a function that waits makes the caller wait with it:

```patina
actor Stage {
    fn walk_in() {
        print("walks in at tick {clock.now()}")
        wait 1s
    }

    fn scene() {
        walk_in()
        print("speaks at tick {clock.now()}")
        wait 2s
        print("bows at tick {clock.now()}")
    }

    on start {
        scene()
    }
}
```

```text
walks in at tick 0
speaks at tick 10
bows at tick 30
```

`scene` and `walk_in` pause together, as one **task**: a chain of calls that pauses and
resumes as a whole. If the task is stopped, every function in it stops.

A handler whose code waits, like this `on start`, runs that code as a task of its own.
Its first lines run when the host next resumes paused code, not inside the event's run.
`wait f()` writes the same call with the wait spelled out, and gives what `f` returns.

## Waiting until something holds

`wait until` pauses until a condition is true. Add `at_most:` to give up after a time:

```patina
actor Ferry {
    var aboard = 0

    on tick {
        if clock.now() % 4 == 0 && clock.now() < 14 {
            aboard += 1
        }
    }

    fn sail() {
        let full = wait until aboard >= 3, at_most: 2s
        if full {
            print("full at tick {clock.now()}")
        } else {
            print("left half empty at tick {clock.now()}")
        }
        aboard = 0
    }

    on start {
        sail()
        sail()
    }
}
```

```text
full at tick 12
left half empty at tick 32
```

- The condition is checked first. If it already holds, the code doesn't pause.
- With `at_most:`, the wait gives `true` when the condition came true and `false` when
  the time ran out. Without it, the wait gives nothing.
- The first trip fills at tick 12. Boarding stops at tick 14, so the second trip waits
  its full two seconds.

## Waiting for an event

`wait` followed by an event pauses until that event is raised, and gives its values:

```patina
actor Quiz {
    event answered(choice: int)

    on tick {
        if clock.now() == 7 {
            emit answered(choice: 2)
        }
    }

    fn ask() {
        print("question asked at tick {clock.now()}")
        let choice = wait answered
        print("answer {choice} at tick {clock.now()}")
        let late = wait answered, at_most: 1s
        print("second answer: {late ?? -1} at tick {clock.now()}")
    }

    on start {
        ask()
    }
}
```

```text
question asked at tick 0
answer 2 at tick 7
second answer: -1 at tick 17
```

- An event with one value gives that value. An event with several gives a struct with a
  field for each (`k.who`), and an event with none gives nothing.
- Only an event raised after the wait began counts. An earlier one is missed.
- With `at_most:`, the wait gives an optional: `none` when the time ran out first. The
  `??` supplies a value for that case.

You can wait for your own unit's events and for those of a unit it needs (`wait
door.opened`). You can also wait for events the host fires, such as the toy's `knock`.
The [Events](events.md) chapter covers raising and handling events.

## Racing with `wait first`

`wait first` waits for several things at once and takes whichever happens first:

```patina
actor Quiz {
    event answered(choice: int)
    var score = 0

    on tick {
        if clock.now() == 7 {
            emit answered(choice: 2)
        }
    }

    fn ask() {
        let points = wait first {
            answered => 10
            1s => 0
        }
        score += points
        print("{points} points at tick {clock.now()}")
    }

    on start {
        ask()
        ask()
    }
}
```

```text
10 points at tick 7
0 points at tick 17
```

- Each arm is an event, a time, `until` a condition, or a call to a function that waits.
  An event arm doesn't give the event's values; its arm's value is what you write.
- The winning arm gives the value, as an arm of a `match` does.
- The losing arms are cancelled. A call that lost stops, and its `defer` blocks run.
- An arm that already holds wins at once. When two arms are ready together, the first
  one written wins.

Use `wait first` for a time limit on anything that isn't a condition or an event, such
as a call. `at_most:` works only on `wait until` and event waits.

## Running code alongside with `start`

`start` runs a function that waits **alongside** the code that started it, and gives a
`Task`. The starting code doesn't pause:

```patina
actor Blaster {
    var ready = true
    var shots = 0

    fn recharge() {
        wait 0.5s
        ready = true
    }

    on tick {
        if ready {
            ready = false
            shots += 1
            print("shot {shots} at tick {clock.now()}")
            start recharge()
        }
    }
}
```

```text
shot 1 at tick 1
shot 2 at tick 7
shot 3 at tick 13
```

- A started call's first lines run when the host next resumes paused code. On the toy,
  that comes after each tick's handlers.
- So `recharge` starts at tick 1 and sets `ready` at tick 6, after that tick's `on tick`
  has run. The next shot comes at tick 7: six ticks apart, not five.
- Starting a function that doesn't wait is an error. It would do the same as calling
  it.

```patina fails=P0813
actor Blaster {
    var shots = 0

    fn fire() {
        shots += 1
    }

    on start {
        start fire()
    }
}
```

The fix is to call it: `fire()`.

## Cancelling a task

Keep the `Task` in a var, and call `cancel()` on it to stop the task:

```patina
actor Launch {
    var timer: Task? = none

    fn count_down(from: int) {
        defer { print("countdown over at tick {clock.now()}") }
        var n = from
        while n > 0 {
            print("{n}...")
            wait 1s
            n -= 1
        }
        print("liftoff")
    }

    on start {
        timer = start count_down(5)
    }

    on tick {
        if clock.now() == 25 {
            timer?.cancel()
            print("abort at tick {clock.now()}")
        }
    }
}
```

```text
5...
4...
3...
abort at tick 25
countdown over at tick 25
```

- The task stops at the wait it is paused at. Its `defer` blocks run, so cleanup code
  goes in a `defer`.
- The var is a `Task?` because no countdown runs before `on start`. The `?.` cancels
  only when there is one.
- A task cancelled before its first lines run never runs them.
- A task belongs to the unit copy that started it. When that copy goes away, its tasks
  stop.

Without the abort, the countdown reaches `liftoff` at tick 50, and the `defer` prints
after it.

## Where a wait can stand

A wait stands on a line of its own. It can be a statement, or the value of a `let`, an
assignment or a `return`. It can also open an arm of a `match` or `wait first` that is
itself on such a line. It can't sit inside an argument, a condition or a sum:

```patina fails=P0811
actor Quiz {
    event answered(choice: int)
    var total = 0

    fn add(n: int) {
        total += n
    }

    fn ask() {
        add(wait answered)
    }
}
```

The fix gives the wait its own line: `let choice = wait answered`, then `add(choice)`.

Some code can't wait at all:

| Code | Why it can't wait | Error |
|---|---|---|
| A function that can fail | Other code would see its half-done changes while it waits | P0807 |
| A `defer` block | It cleans up at once, even when a task is cancelled | P0805 |
| A closure or a struct's function | It only computes a value | P0822, P0815 |
| A trait's function | Its caller doesn't know which unit answers | P0818 |
| A loop over a map, or over units | Entries might change or go while it waits; loop over a map's keys instead | P0819 |
| Code holding a unique value | A wait ends the run, so the value must be put somewhere first | P0724 |
| A started call's arguments | They are worked out in the starting run, before the task starts | P0806 |

A `while` loop that never waits, and can't change what its condition reads, would run
forever inside one tick. The compiler refuses it (P0821), and `wait until` is the fix. A
loop that waits, like the patrol in [repeating until stopped](#repeating-until-stopped),
is fine.

## Paused code across saves and edits

Paused code is part of your unit's state. When the host saves, it keeps each paused call
with the locals it still needs. After a load, the call goes on from its wait:

```patina
actor Saver {
    var total = 0

    fn count(from: int) {
        var n = from
        while n < from + 3 {
            wait 0.5s
            n += 1
            total += n
            print("n {n} at {clock.now()}")
        }
    }

    on start {
        start count(10)
    }
}
```

The toy's conformance case `conformance/core/wait_reload.pta` runs this actor and saves
and loads it at ticks 5 and 12. The output is the same as a run without the reloads:

```text
n 11 at 5
n 12 at 10
n 13 at 15
```

The same mechanism applies your edits to a running game. When you save a script, the
host saves the state from the old build and loads it into the new one:

- **Vars carry over by name.** A var of the same type keeps its value, and `int` to
  `float` or `T` to `T?` widens. A var renamed with `was` keeps the old name's value.
  A new var, or one whose type changed in any other way, starts at its starting value.
- **A paused call carries on in the new code** when its function still has the wait it
  paused at, with the same locals. Changing what the call prints after its wait shows at
  once.
- **A paused call is dropped** when you change its function around its wait: you add a
  local, or move or change the wait. It never resumes into code that moved.

In the toy's case `conformance/core/swap_paused.pta`, the new build changes `print` text
in `bake` and adds a local to `knead`. After the swap, `bake` carries on with its new
text, and the runner notes that `knead`'s paused call was dropped:

```text
loaf 1 at 3
~ `Baker.knead` changed around a wait: a call paused in it is dropped
bread 2 at 6
bread 3 at 9
bread 4 at 12
```

A wait is known by what it says (`wait 0.5s`, or the call it waits for) and the locals
it keeps, not by its line number. So an edit that changes neither, such as new text in a
`print` after the wait, keeps its paused calls going.

The rules in [where a wait can stand](#where-a-wait-can-stand) are what make saving
safe. A wait ends a run, and the host saves between runs. So whatever a paused call
holds must still make sense when it resumes:

- A function that can fail would leave its half-done changes in the saved state.
- A unique value held across a wait would be in no var or map when the game saves.
- A loop over a map would carry on over entries that may have changed or gone.

Patina refuses all three, so a saved paused call can always resume.

> [!NOTE]
> Hosts differ in what they do with a call whose wait changed. While you develop,
> Manifold lets the call finish on its old code. In a release it drops the call and runs
> the component's `on load`. See [Hosts](hosts.md) and the
> [Manifold docs](https://docs.manifold.quest/).

## Common patterns

### Countdowns

Loop over the count and wait inside the loop, as `count_down` does in
[cancelling a task](#cancelling-a-task). Start it, keep its `Task`, and cancel it to
abort. Put the cleanup in a `defer` so it runs either way.

### Sequences

Write the steps in order with waits between them, as `scene` does in
[calling a function that waits](#calling-a-function-that-waits). Split long sequences
into functions that wait; calling one makes the caller wait for it.

### Time limits

Use `at_most:` on a condition or an event, or race a time arm in `wait first` against
anything else. [Racing with `wait first`](#racing-with-wait-first) shows a quiz with a
one-second limit.

### Cooldowns

Clear a flag, start a task that waits and sets it again, and check the flag before
acting. The blaster in [running code alongside](#running-code-alongside-with-start)
fires this way.

### Repeating until stopped

A `while true` loop that waits repeats until its task is cancelled:

```patina
actor Guard {
    var patrol: Task? = none

    fn walk() {
        while true {
            print("left gate at tick {clock.now()}")
            wait 1s
            print("right gate at tick {clock.now()}")
            wait 1s
        }
    }

    on start {
        patrol = start walk()
    }

    on tick {
        if clock.now() == 35 {
            patrol?.cancel()
            patrol = none
            print("off duty at tick {clock.now()}")
        }
    }
}
```

```text
left gate at tick 0
right gate at tick 10
left gate at tick 20
right gate at tick 30
off duty at tick 35
```

For work at a fixed rate that never pauses, a timer such as `on every 2s` says it in one
line. A timer whose code waits skips its turns while its last run is still going.

## In the reference

- [Waits and tasks](../reference/waits-and-tasks.md): every form of `wait`, where a wait
  may stand, `start`, `Task`, and paused calls through saves and edits
- [Statements](../reference/statements.md): `defer` and loops
- [Events](../reference/events.md): events a wait can hear
- [Items](../reference/items.md): vars carried across a reload, and `was`
- [Error codes P08xx](../reference/errors/p08.md): P0805 to P0822 cover waits and tasks
- [Writing a host](../hosts.md#paused-calls): how a host resumes and saves paused calls
