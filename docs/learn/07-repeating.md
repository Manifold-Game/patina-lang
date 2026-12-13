# Repeating: ticks, timers and loops

Games repeat things all the time: a clock ticks, an enemy checks where you are, a
countdown counts down. In this lesson you'll build a rocket launch. It counts down from
3, burns its fuel one second at a time, and reports the time while it flies. On the way
you'll learn the three ways Patina repeats code: on every tick, on a timer, and with a
loop.

## Repeating over time: `on tick`

A **loop** is code that repeats. You've met one already: `on tick` runs again on every
tick of the game's clock. Make a new project folder, `learn/rocket`, with its
`scripts` folder and this `patina.toml`:

```toml
[package]
name = "rocket"
host = "toy"
```

Save this as `learn/rocket/scripts/rocket.pta`:

```patina file=scripts/rocket.pta
actor Rocket {
    on start {
        print("On the pad at tick {clock.now()}")
    }

    on tick {
        print("Tick {clock.now()}")
    }
}
```

`clock` is the game's clock. `clock.now()` uses the dot from lesson 5 to ask it which
tick it is now, and it has brackets because it is a call, like `round(2.5)` in lesson 4.
Before the first tick, while `on start` runs, the answer is 0.

```sh
patina run learn/rocket --ticks 3
```

```text
On the pad at tick 0
Tick 1
Tick 2
Tick 3
```

**Try it:** run it with `--ticks 5`. The last line is now `Tick 5`.

## Timers: `on every`

Running something on every tick is often too much. A **timer** is a handler that runs
every so often. Replace `on tick` with `on every 1s`:

```patina file=scripts/rocket.pta
actor Rocket {
    on start {
        print("On the pad at tick {clock.now()}")
    }

    on every 1s {
        print("One second: tick {clock.now()}")
    }
}
```

The toy runs 10 ticks every second, so `on every 1s` runs on ticks 10, 20, 30:

```sh
patina run learn/rocket --ticks 30
```

```text
On the pad at tick 0
One second: tick 10
One second: tick 20
One second: tick 30
```

A timer takes any time from lesson 4, such as `500ms` or `2s`. It also takes a count of
ticks, written with the unit `t`: `on every 2t` means every second tick.

**Try it:** change the timer to `on every 2t` and run with `--ticks 10`. It now prints on
ticks 2, 4, 6, 8 and 10.

## Repeating right now: `for`

Now the countdown. You could write three `print` lines, but a loop says it once. A
**range** is a run of whole numbers: `1..3` means 1, 2 and 3, both ends included. A
`for` loop runs its block once for each number in a range. Replace your script with
this countdown:

```patina file=scripts/rocket.pta
actor Rocket {
    on start {
        for n in 3 down_to 1 {
            print("{n}...")
        }
        print("Liftoff at tick {clock.now()}")
    }
}
```

Read `for n in 3 down_to 1` as "for each number n from 3 down to 1". Each time round the
loop, `n` holds the next number. `n` is a local, so it only exists inside the loop's
block.

```sh
patina run learn/rocket --ticks 0
```

```text
3...
2...
1...
Liftoff at tick 0
```

Ranges come in a few shapes:

- `1..3` counts up from 1 to 3: 1, 2, 3.
- `3 down_to 1` counts down: 3, 2, 1.
- `0 until 3` leaves the last number out: 0, 1, 2.
- `0..10 step 5` counts in fives: 0, 5, 10.

**Try it:** a loop can do work as well as print. Put this in `rocket.pta` in place of
the countdown and run it. It adds up every number from 1 to 100:

```patina file=scripts/rocket.pta
actor Rocket {
    on start {
        var total = 0
        for n in 1..100 {
            total += n
        }
        print("1 to 100 adds up to {total}")
    }
}
```

```text
1 to 100 adds up to 5050
```

Look at the countdown's last line again: `Liftoff at tick 0`. A `for` loop does all its
turns at once, in the same tick. That is what you want for adding up numbers, but a real
countdown should take a second per number. The next section fixes that.

## Waiting: `while` and `wait`

A **wait**, such as `wait 1s`, pauses this piece of code for a time. The rest of the game
keeps going meanwhile, and then your code carries on from the next line.

**Try it:** put the countdown back, add `wait 1s` inside its loop, after the `print`,
and run with `--ticks 40`. The numbers now come out a second apart, and the last line
becomes `Liftoff at tick 30`: three waits of 10 ticks each.

A `while` loop repeats its block as long as a condition is true. It suits a loop that
runs until something changes, such as fuel running out. Here is the whole rocket, with
the waiting countdown, a `while` loop that burns the fuel, and the timer back:

```patina file=scripts/rocket.pta
actor Rocket {
    var fuel = 3

    on start {
        for n in 3 down_to 1 {
            print("{n}...")
            wait 1s
        }
        print("Liftoff at tick {clock.now()}")
        while fuel > 0 {
            print("Burning fuel: {fuel} left")
            fuel -= 1
            wait 1s
        }
        print("Out of fuel at tick {clock.now()}")
    }

    on every 1s {
        print("Tick {clock.now()}")
    }
}
```

```sh
patina run learn/rocket --ticks 70
```

```text
3...
Tick 10
2...
Tick 20
1...
Tick 30
Liftoff at tick 30
Burning fuel: 3 left
Tick 40
Burning fuel: 2 left
Tick 50
Burning fuel: 1 left
Tick 60
Out of fuel at tick 60
Tick 70
```

Each turn, the `while` checks `fuel > 0`. If it is true, the block runs: it prints,
burns one fuel and waits a second. When `fuel` reaches 0 the check is false, and the
code goes on after the loop. While `on start` waits, the timer still runs, so the
timer's lines and the rocket's lines take turns.

**Try it:** start with `var fuel = 5`. The rocket now runs out at tick 80, so run with
`--ticks 90` to see it.

## Warnings: the script still runs

What if a `while` loop has no `wait`? Here is a shorter rocket whose loop never waits.
Save it as `rocket.pta` and run it with `--ticks 0`:

```patina file=scripts/rocket.pta warns=P0890
actor Rocket {
    var fuel = 3

    on start {
        while fuel > 0 {
            print("Burning fuel: {fuel} left")
            fuel -= 1
        }
        print("Out of fuel at tick {clock.now()}")
    }
}
```

```text
scripts/rocket.pta:5:9 P0890 this loop never waits, so all its turns run in one tick
  help: to wait for something to happen, use `wait until`, or `wait` inside the loop; to count, use `for i in a..b`
Burning fuel: 3 left
Burning fuel: 2 left
Burning fuel: 1 left
Out of fuel at tick 0
```

The first line looks like an error, and it is read the same way: where, the code, the
message, then help. But this one is a **warning**: a note that something looks wrong.
The script still runs, and its output follows the warning. Here
Patina guessed right. A `while` that never waits does all its turns in one tick, so a
counting loop like this one reads better as a `for`. (`wait until` is another kind of
wait; you won't need it in this track.)

## Leaving early: `break` and `continue`

Sometimes a loop should skip a turn, or stop before the range runs out. `continue`
skips the rest of this turn and goes on to the next one. `break` leaves the loop
straight away:

```patina file=scripts/rocket.pta
actor Rocket {
    on start {
        var fuel = 0
        for tank in 1..10 {
            if tank == 2 {
                continue // tank 2 is empty
            }
            fuel += 1
            print("Filled from tank {tank}, fuel {fuel}")
            if fuel == 3 {
                break
            }
        }
        print("Full with {fuel} fuel")
    }
}
```

```text
Filled from tank 1, fuel 1
Filled from tank 3, fuel 2
Filled from tank 4, fuel 3
Full with 3 fuel
```

Tank 2 is skipped, and the loop stops after tank 4, though the range goes up to 10.

**Try it:** change `fuel == 3` to `fuel == 5`. The loop now fills from tanks 1, 3, 4, 5
and 6.

## Common mistakes

**A loop that never ends.** Forget to change `fuel` inside a `while` that also has no
wait:

```patina file=scripts/rocket.pta fails=P0821
actor Rocket {
    var fuel = 3

    on start {
        while fuel > 0 {
            print("Burning fuel: {fuel} left")
        }
    }
}
```

```text
scripts/rocket.pta:5:9 P0821 This loop never waits, so it would run forever in one tick.
  help: Use `wait until fuel <= 0`. It pauses until then, and the rest of the world carries on meanwhile.
```

Nothing in the loop ever makes `fuel > 0` false, so it would repeat forever and the game
would never reach its next tick. This time it is an error, not a warning, so nothing
runs.

The help line guesses that you meant to wait for the fuel to run out some other way, with
`wait until`. That isn't what this rocket needs. Help lines are good guesses, not
orders: here the real fix is the line you forgot, `fuel -= 1`.

Patina can only catch this when the loop never waits. Put a `wait 1s` in that loop
without the `fuel -= 1`, and the script runs, but it burns for ever: with `--ticks 30` it
prints `Burning fuel: 3 left` four times, once at the start and once a second after
that. When a run keeps saying the same thing, check that the loop changes what its
condition asks about.

**Writing a range in words.** Patina wants `1..3`, not `1 to 3`:

```patina file=scripts/rocket.pta fails=P0906
actor Rocket {
    on start {
        for n in 1 to 3 {
            print("{n}")
        }
    }
}
```

```text
scripts/rocket.pta:3:18 P0906 `for` loops over a list: one from a query, or one written out (`for n in [3, 2, 1]`)
scripts/rocket.pta:3:20 P0101 expected `{` after the list, found `to`
```

Read the first error's start: Patina was looking for something to loop over and didn't
find it. The rest of the message talks about lists, which come in lesson 9, and queries,
which this track doesn't need. All it needs here is a range: write `for n in 1..3`, and
both errors go away.

## What you learned

- A **loop** is code that repeats. `on tick` repeats on every tick, and `clock.now()`
  tells you which tick it is.
- A **timer**, `on every 1s` or `on every 2t`, runs every so often. The toy runs 10
  ticks a second.
- `for n in 1..3` repeats right now, once per number in a **range**. Ranges can use
  `..`, `until`, `down_to` and `step`.
- `while` repeats as long as a condition is true, and a **wait** like `wait 1s` pauses
  that code while the game goes on.
- A **warning** points at something that looks wrong, but the script still runs.
- `continue` skips to the next turn; `break` leaves the loop.

Next: [Functions: recipes you name](08-functions.md)
