# Failure

A function that can fail says so in its signature, and every caller says what happens
when it does. There are no exceptions and no `Result` type to unwrap: a call that can
fail gives its value or a reason, and the compiler holds each caller to handling both.

## Declaring and failing

`fails E` after a function's result says it can fail with a case of the enum `E`, its
**reasons** (P0702). `fail .case` stops it with that reason, and may give the case's
values: `fail .too_poor(need: 5)`. `fail` stands only in a function that says it fails
(P0704), and is given a case of its enum (P0705).

```patina
enum BuyError { sold_out, too_poor(need: int) }

actor Shop {
    var stock = 1
    var purse = 5

    fn buy(price: int) -> int fails BuyError {
        if stock < 1 { fail .sold_out }
        if purse < price { fail .too_poor(need: price - purse) }
        stock -= 1
        purse -= price
        return stock
    }

    on start {
        let left = buy(3) ?? -1
        print("{left} left")
    }
}
```

A handler can't fail: it handles failures itself. A function that can fail can't wait
(P0807), so its half-done state is never seen by other code, and can't be started as a
task (P0812).

## Handling a failure

A caller must handle a call that can fail (P0703), in one of these ways:

- `match` every case, with the success as a type arm (`left: int =>`);
- `?? fallback`, as for `none` (`?? return`, `?? 0`, `?? fail .other_reason`);
- `try f()`, which passes the failure up unchanged, in a function that `fails` with the
  same enum (P0709);
- `if let x = f()`, which takes the success alone and drops the reason.

Dropping the result is an error. `try` on a call that can't fail is P0708, and `??`
after something that can neither fail nor be `none` is P0710.

```patina
enum Refusal { closed, too_poor }

actor Toll {
    let open = true
    let fee = 3
    var collected = 0

    fn charge(purse: int) -> int fails Refusal {
        if !open { fail .closed }
        if purse < fee { fail .too_poor }
        return fee
    }

    fn charge_twice(purse: int) -> int fails Refusal {
        let first = try charge(purse)
        return first + try charge(purse - first)
    }

    on start {
        match charge(10) {
            paid: int => { collected += paid }
            .closed => print("The gate is closed.")
            .too_poor => print("You can't pay.")
        }
        collected += charge_twice(5) ?? 0
        if let paid = charge(4) {
            collected += paid
        }
    }
}
```

## What a failure undoes

A function that fails leaves no trace: what it changed (the vars of the mod's units, every
change to a list or map they hold, a value put in place of a key's included, and the
events it raised) is undone, even when its caller handles the failure, together with the
work of its arguments. Its `defer`s ran, and their changes
are undone with the rest.

```patina
enum NoFunds { short }

actor Bank {
    var balance = 10
    var log = 0

    fn take(n: int) -> int fails NoFunds {
        balance -= n
        log += 1
        if balance < 0 { fail .short }
        return balance
    }

    on start {
        let a = take(4) ?? -1     // 6: balance 6, log 1
        let b = take(20) ?? -1    // -1: balance still 6, log still 1
        print("{a} {b}")
    }
}
```

What a call asked of the host is the host's to undo: the generic backend undoes the
module's own state, and a call the host has already answered (the toy's `store.set`)
stays done. A host that wants such calls undone holds them until the run ends, as
Manifold's engine does.

## Faults

A run can also stop on a **fault**: a mistake the code didn't foresee, such as an `int`
that overflows, `div` by zero, an index written outside a list, or a value that had to be
there and wasn't. A fault isn't a reason: no caller handles it. The run is undone whole,
nothing after it runs, and the host reports it with its line. The host goes on running;
the next run starts from the state the last good run left.

A host stops a run that uses more than it allows, as a fault too: a loop that never
ends, a function that calls itself without end, a list, map or string that grows past
the memory a run may use (2 GiB at most). Such a fault says which it was, and has no
line. `patina run` allows two thousand million steps and calls nested up to 10,000 deep;
another host's limits are its own.

```patina
actor Doomed {
    saved var ticks = 0
    var big = 9223372036854775806

    on tick {
        ticks += 1
        big += 1      // the second tick overflows: that run is undone
    }
}
```
