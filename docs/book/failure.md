# Failure

Some work can't always be done: a shop runs out of stock, a player can't pay. In this
chapter you say which functions can fail and why, and handle each failure where it
happens. You also learn the rule that makes failure safe: a failed call is undone.

## The run is the unit of work

The host runs your code in pieces. Each piece is a **run**:

- an `on start` handler;
- each time a timer or `on tick` fires;
- each handler of an event, including the host's events;
- a call the host makes into your mod;
- each stretch of a paused call, from one `wait` to the next.

Nothing else runs between two lines of a run. No other handler, timer or player action
cuts in. When a run ends, its changes are kept and its events are heard
([Events](events.md#handlers-run-after-the-run-that-raised-them)).

Failure works on the same pieces. A call that fails is a small run nested inside the
caller's, and it is undone as a whole. A run that stops on a mistake in the code is undone
as a whole too. The rest of this chapter builds on that.

## Saying a function can fail: `fails` and `fail`

A function that can fail says so in its signature, after its result. The reasons are the
cases of an ordinary enum.

```patina
enum BuyError { sold_out, too_poor(need: int) }

actor Shop {
    var stock = 1
    var gold = 0

    fn buy(price: int, purse: int) -> int fails BuyError {
        if stock < 1 { fail .sold_out }
        if purse < price { fail .too_poor(need: price - purse) }
        stock -= 1
        gold += price
        return stock
    }

    on start {
        let left = buy(5, purse: 9) ?? -1
        print("{left} left, {gold} gold")
    }
}
```

- `-> int fails BuyError` says `buy` gives an `int`, or fails with a case of `BuyError`.
  A function that gives nothing back writes `fails BuyError` alone.
- `fail .sold_out` stops the function with that reason. A case may carry values:
  `fail .too_poor(need: price - purse)`.
- `fail` stands only in a function that says it fails (P0704).

There are no exceptions and no `Result` type to unwrap. A call that can fail gives its
value or a reason, and the compiler makes every caller handle both. You can read from a
signature alone whether a call can fail.

Use `fails` when the caller needs to know why. When there is nothing to explain, give back
an optional (`int?`) instead. [Values and types](values-and-types.md) covers optionals.

## Handling a failure

Every call that can fail must be handled. There are four ways:

| You write | What happens on failure |
|---|---|
| `match buy(5, purse: 9) { … }` | the arm for that reason runs |
| `buy(5, purse: 9) ?? -1` | you get the fallback instead |
| `try buy(5, purse: 9)` | your function fails with the same reason |
| `if let left = buy(5, purse: 9) { … }` | the block is skipped, and the reason dropped |

The fallback after `??` may also be `return`, or `fail` with a reason of your own. When
the function gives nothing back, the fallback may be a call that gives nothing too:
`craft_chair() ?? print("no chair")`, as in
[Designing with failure in mind](#designing-with-failure-in-mind).

Forgetting to handle a call is an error (P0703):

```patina fails=P0703
enum Oops { broken }

actor Lamp {
    var lit = 0

    fn light() -> int fails Oops {
        fail .broken
    }

    on start {
        lit = light()
    }
}
```

The compiler offers the fix: `match` the cases, give a fallback with `??`, or pass the
failure up with `try`.

## Matching a failure

`match` on a call that can fail has one arm for the success and one for each reason. The
success arm names the value's type.

```patina
enum BuyError { sold_out, too_poor(need: int) }

actor Shop {
    var stock = 1

    fn buy(price: int, purse: int) -> int fails BuyError {
        if stock < 1 { fail .sold_out }
        if purse < price { fail .too_poor(need: price - purse) }
        stock -= 1
        return stock
    }

    fn serve(purse: int) {
        match buy(5, purse: purse) {
            left: int => print("sold, {left} left")
            .sold_out => print("nothing left")
            .too_poor(need) => print("you need {need} more")
        }
    }

    on start {
        serve(3)
        serve(9)
        serve(9)
    }
}
```

It prints:

```text
you need 2 more
sold, 0 left
nothing left
```

- `left: int =>` is the success arm. It runs with the value `buy` gave.
- `.too_poor(need) =>` takes the case's value apart, by position.
- A `match` must cover the success and every reason (P0712). Add a reason to the enum,
  and the compiler shows you each `match` that needs a new arm.

## Passing a failure up with `try`

`try` hands a failure to your own caller, unchanged. Your function must fail with the same
enum (P0709). To turn one failure into another, use `?? fail`.

```patina
enum Refusal { closed, too_poor }
enum TripError { stuck }

actor Road {
    var open = true
    var fee = 3

    fn pay_toll(purse: int) -> int fails Refusal {
        if !open { fail .closed }
        if purse < fee { fail .too_poor }
        return purse - fee
    }

    fn cross_twice(purse: int) -> int fails Refusal {
        let after_one = try pay_toll(purse)
        return try pay_toll(after_one)
    }

    fn travel(purse: int) -> int fails TripError {
        return cross_twice(purse) ?? fail .stuck
    }

    on start {
        print("left after two tolls: {cross_twice(10) ?? -1}")
        print("left after two tolls: {cross_twice(5) ?? -1}")
        if let left = travel(8) {
            print("travelled with {left} left")
        }
    }
}
```

It prints:

```text
left after two tolls: 4
left after two tolls: -1
travelled with 2 left
```

- `try` works like Rust's `?`. It reads as "do this, and if it fails, so do I".
- `travel` speaks of a trip, not a toll, so it gives its own reason: `?? fail .stuck`.
- `try` on a call that can't fail is P0708.

## A failed call leaves no trace

This is the central rule: a function that fails is undone. What it changed in your
units' vars goes back to what it was. The events it raised are dropped. This holds even
when the caller handles the failure.

```patina
enum NoFunds { short }

actor Bank {
    var balance = 10
    var withdrawals = 0
    event withdrew(amount: int)

    fn take(amount: int) -> int fails NoFunds {
        balance -= amount
        withdrawals += 1
        emit withdrew(amount: amount)
        print("taking {amount}")
        if balance < 0 { fail .short }
        return balance
    }

    on start {
        let a = take(4) ?? -1
        let b = take(20) ?? -1
        print("a {a}, b {b}, balance {balance}, withdrawals {withdrawals}")
    }

    on withdrew(amount: int) {
        print("heard: withdrew {amount}")
    }
}
```

It prints:

```text
taking 4
taking 20
a 6, b -1, balance 6, withdrawals 1
heard: withdrew 4
```

- The second `take` lowered the balance to -10 and counted a withdrawal, then failed.
  Both changes are gone: the balance is 6 and the count is 1.
- Its `withdrew` event is dropped. The handler hears only the first withdrawal.
- Its `print` still shows. A handled failure is your code's own path, so what it printed
  stands.

The undo covers everything the failed call did, including the functions it called, the
tasks it started, and the work of its arguments. In `take(next_amount())`, if `take`
fails, what `next_amount` changed is undone too.

Why work this way? A game's state is often left half changed: gold taken but no item
given, a door marked open with no event sent. Patina removes that whole class of bug. You
write the happy path, and a failure anywhere puts things back
([Design decisions](../decisions.md#failure)).

## What a failed run leaves behind

| | After a failed call |
|---|---|
| Vars of your mod's units | put back |
| Events it raised | dropped |
| Tasks it started | dropped; they never run |
| What its `defer`s changed | put back |
| What it printed | still shown |
| What it asked of the host | the host's to undo |

The last row needs care. The toy host answers `store.set` at once, so a value stored by a
failed call stays stored:

```patina
enum Oops { bad }

actor Note {
    var count = 0

    fn write() -> int fails Oops {
        count += 1
        store.set("written", value: 1)
        fail .bad
    }

    on start {
        let n = write() ?? 0
        print("count {count}, n {n}")
    }
}
```

It prints `count 0, n 0`, and the toy's store ends with `written = 1`. The var was put
back; the host call was not. A host that wants such calls undone holds them until the run
ends, as Manifold's engine does ([Writing a host](../hosts.md#runs-as-transactions)).

## Cleaning up with `defer`

`defer { … }` runs its block when the block it is written in ends, however it ends. That
may be a `return`, the last line, a `break` or a `fail`. It may also be a waiting task
that is cancelled.

```patina
enum Jam { stuck(turns: int) }

actor Vault {
    var state = "idle"
    var opened = 0

    fn unlock(turns: int) -> int fails Jam {
        state = "turning"
        defer {
            state = "idle"
            print("defer ran")
        }
        if turns > 3 { fail .stuck(turns: turns) }
        opened += 1
        return opened
    }

    fn peek(turns: int) {
        state = "peeking"
        defer { state = "idle" }
        if turns > 3 { return }
        print("peeking: state is {state}")
    }

    on start {
        let n = unlock(5) ?? 0
        print("after a jam: {n} opened, state {state}")
        peek(9)
        print("after an early return: state {state}")
    }
}
```

It prints:

```text
defer ran
after a jam: 0 opened, state idle
after an early return: state idle
```

- In `unlock`, the `defer` ran when the function failed, so its line printed. Its change
  was undone with the rest. `state` is `"idle"` because the whole call was put back.
- In `peek`, nothing fails. The early `return` would have left `state` as `"peeking"`,
  and the `defer` sets it back.

So in a function that fails, you don't need `defer` to restore state: the undo does it.
Use `defer` for the exits that are not failures: early returns, `break`, and tasks that
are cancelled while they wait ([Waits and tasks](waits-and-tasks.md)). A `defer` can't
wait (P0805), and can't `return` or `fail` (P0816).

## Faults

A **fault** is a mistake the code didn't foresee. An `int` that overflows is one, and so
is `div` by zero. So are a write to a list at a place outside it, and a value that had to
be there and wasn't. A fault is not a reason, and no caller handles it. The whole run is
undone, and the host reports it with its line.

```patina
actor Splitter {
    saved var good_ticks = 0
    event counted(n: int)

    on tick {
        good_ticks += 1
        emit counted(n: good_ticks)
        print("tick {clock.now()}")
        let share = 12 div (3 - clock.now())
        print("share {share}")
    }

    on counted(n: int) {
        print("heard {n}")
    }
}
```

Run for four ticks on the toy, it prints:

```text
tick 1
share 6
heard 1
tick 2
share 12
heard 2
undone: tick 3
! fault in Splitter.tick: scripts/main.pta:9: `div` by zero
store Splitter--version = 1
store Splitter.good_ticks = 2
```

- On tick 3, `3 - clock.now()` is zero. The run is undone: `good_ticks` stays 2, and
  `counted` is never heard.
- The line it printed before the fault shows, marked `undone: `.
- Had `counted`'s handler faulted instead, only the handler's run would be undone. The
  tick that raised the event would stand.
- The toy's runner stops at the first fault, once the event's other handlers have run. A game host reports the fault and goes on.
  The next run starts from the state the last good run left.

An overflow is a fault rather than a silent wrap, on every host and in every build. A
wrapped number would corrupt your state quietly; a fault stops it at the line.

A host can refuse a call, too, and the run then ends the same way. The toy refuses
`store.spend` when the key keeps less than you ask for:

```patina
actor Purse {
    var spent = 0

    on start {
        spent += 1
        print("spending")
        let left = store.spend("coins", count: 3)
        print("left {left}")
    }
}
```

Run on a fresh store, it prints:

```text
undone: spending
! fault in Purse.start: scripts/main.pta:7: `Store.spend` was refused: `coins` keeps 0, less than 3
```

A refusal is the host's, not a reason of yours. The call can't fail as far as your code
knows, so `store.spend(…) ?? 0` is P0710. Check first where you can: the toy's
`store.get` tells you what a key keeps.

## Handlers can't fail

A handler has no caller to hand a failure to, so it can't fail. It handles failures
itself. A `try` in a handler is P0709:

```patina fails=P0709
enum Oops { bad }

actor Lamp {
    fn risky() -> int fails Oops {
        fail .bad
    }

    on tick {
        let n = try risky()
    }
}
```

Write `risky() ?? 0`, a `match`, or an `if let` instead.

A function that can fail also can't `wait` (P0807). If it could, other code would run
while it was half done, and could see changes that a later failure undoes. Decide first,
in a function that fails; then `start` the slow part ([Waits and tasks](waits-and-tasks.md)).

```patina fails=P0807
enum Oops { bad }

actor Oven {
    fn bake() -> int fails Oops {
        wait 1s
        return 1
    }
}
```

## Designing with failure in mind

Write each function that fails **check first**: test everything that could stop it, then
make the changes. Nothing runs between your check and your change, so a check that passed
still holds when you act on it.

```patina
enum CraftError { no_wood, no_nails(short: int) }

actor Workshop {
    var wood = 5
    var nails = 6
    var chairs = 0

    fn craft_chair() fails CraftError {
        if wood < 2 { fail .no_wood }
        if nails < 4 { fail .no_nails(short: 4 - nails) }
        wood -= 2
        nails -= 4
        chairs += 1
        store.set("chairs", value: chairs)
    }

    on start {
        craft_chair() ?? print("no chair")
        craft_chair() ?? print("no chair")
        print("{chairs} chairs, {wood} wood, {nails} nails")
    }
}
```

It prints:

```text
no chair
1 chairs, 3 wood, 2 nails
store chairs = 1
```

The undo is a safety net, not the plan. A few habits follow from it:

- Check, then change. Put every `fail` before the first change. The code reads in
  order, and a reader sees the rules first.
- Call the host last. A host may not undo what it already answered. Make calls like
  `store.set` after the last check.
- Fail with a reason the caller can act on. `.no_nails(short: 2)` tells the caller what
  to show the player. If there is nothing to say, give back an optional.
- Keep waits out of the deciding part. A function that fails can't wait. Decide in one,
  then start the slow work.
- Treat a fault as a bug. Check a divisor or an index with `if`, or read a missing value
  with `??`. Don't let a fault stop a run on purpose.

## In the reference

- [Failure](../reference/failure.md): declaring, handling and undoing, and faults.
- [Statements: `fail`, `defer`](../reference/statements.md#defer)
- [Expressions](../reference/expressions.md): `try` and `??`.
- [Waits and tasks](../reference/waits-and-tasks.md): why a failing function can't wait,
  and what cancelling runs.
- [Writing a host: runs as transactions](../hosts.md#runs-as-transactions): how a host
  undoes a run, and [a call the host refuses](../hosts.md#a-call-the-host-refuses).
- [Errors P0701 to P0719](../reference/errors/p07a.md), and
  [P0805, P0807 and P0816](../reference/errors/p08.md).
