# Making decisions

Until now, every line of your scripts ran every time. Games need choices: the door opens
only when you have the keys, the guard lets you through only if they know you. In this
lesson you build a locked door that counts the keys you find and opens once you have
enough. You learn how Patina asks yes-or-no questions, and how it picks which lines to
run from the answer.

## A question with a yes-or-no answer

Make a project folder `learn/door` with a `scripts` folder and this `patina.toml`:

```toml
[package]
name = "door"
host = "toy"
```

Save this as `learn/door/scripts/door.pta`:

```patina file=scripts/door.pta
actor Door {
    let needed = 3
    var keys = 0

    on tick {
        keys += 1
        print("Keys found: {keys}")
        if keys >= needed {
            print("Click. The door opens.")
        }
    }
}
```

Run it for 4 ticks:

```sh
patina run learn/door --ticks 4
```

```text
Keys found: 1
Keys found: 2
Keys found: 3
Click. The door opens.
Keys found: 4
Click. The door opens.
```

On each tick you find a key. The new part is `keys >= needed`, read "keys is more than
or the same as needed". It is a question, and its answer is a **bool**: a yes-or-no
value, written `true` or `false`. On the first two ticks the answer is `false`. From the
third tick on, it is `true`.

These are the questions you can ask about two values. Each one gives a bool:

- `==`: are they the same?
- `!=`: are they different?
- `<` and `>`: is the left one less than, or more than, the right one?
- `<=` and `>=`: less than or the same, more than or the same.

## Doing something only if

`if keys >= needed { ... }` runs the block after it only when the question's answer is
`true`. A question used this way is called a **condition**. When it is `false`, Patina
skips the block and carries on after its `}`. That is why "Click" appears only from the
third tick.

**Try it:** change `>=` to `==`. Now "Click. The door opens." prints only on tick 3,
when you have exactly 3 keys. Change it back to `>=` afterwards.

A common slip is writing `=` where you meant `==`:

```patina file=scripts/door.pta fails=P0301
actor Door {
    var keys = 0

    on tick {
        keys += 1
        if keys = 3 {
            print("Three keys.")
        }
    }
}
```

```text
scripts/door.pta:6:12 P0301 the condition must be a bool, but this is an int
scripts/door.pta:6:17 P0101 expected `{` after the condition, found `=`
```

Remember from lesson 3 that `=` means "put this value in the box". It never asks a
question. So Patina reads `keys` on its own as the condition, finds a number where it
wanted a bool, and then trips over the `=`. Both errors go away when you write `==`.

## Otherwise: else

An `if` can have an `else` block: what to do when the answer is `false`. Change the `if`
in your script to this:

```patina file=scripts/door.pta
actor Door {
    let needed = 3
    var keys = 0

    on tick {
        keys += 1
        if keys >= needed {
            print("Click. The door opens.")
        } else {
            print("Locked. You have {keys} of {needed} keys.")
        }
    }
}
```

```text
Locked. You have 1 of 3 keys.
Locked. You have 2 of 3 keys.
Click. The door opens.
Click. The door opens.
```

Exactly one of the two blocks runs on each tick, never both.

## Remembering with a bool: and, or, not

The door clicks open on tick 3, and then again on tick 4. A real door opens once. The
door needs to remember whether it is open, and a bool is the right kind of box for that:
`var open = false`.

To open only when you have enough keys *and* the door isn't open yet, you join two
questions:

- `a && b` ("and") is `true` when both are `true`.
- `a || b` ("or") is `true` when at least one is `true`.
- `!a` ("not") turns `true` into `false` and `false` into `true`.

You can also chain choices with `else if`: Patina checks each condition in turn and runs
the first block whose answer is `true`. The last `else` catches everything left.

```patina file=scripts/door.pta
actor Door {
    let needed = 3
    var keys = 0
    var open = false

    on tick {
        keys += 1
        if keys >= needed && !open {
            open = true
            print("Click. The door opens.")
        } else if open {
            print("The door is already open.")
        } else {
            print("Locked. You have {keys} of {needed} keys.")
        }
    }
}
```

```text
Locked. You have 1 of 3 keys.
Locked. You have 2 of 3 keys.
Click. The door opens.
The door is already open.
```

Read the first condition aloud: "keys is at least needed, and the door is not open". On
tick 3 both parts are true, so the door opens and `open` becomes `true`. On tick 4,
`!open` is `false`, so the first block is skipped, and `else if open` catches it.

**Try it:** change `needed` to `1`. The door opens on the first tick and says "already
open" after that.

## Choosing words

It would be handy to print the door's state each tick, like `print("Open: {open}")`.
Patina won't put a bool in a slot:

```patina file=scripts/door.pta fails=P0328
actor Door {
    var open = false

    on tick {
        print("Open: {open}")
    }
}
```

The first line of the error is:

```text
scripts/door.pta:5:23 P0328 text shows ints, floats, quantities, strings, enum cases, angles, moments and times of day, but this is a bool
```

That is a long list of kinds you haven't all met yet; the part that matters is the end:
"but this is a bool". A bare `true` or `false` makes a poor message, so Patina asks you
to choose the words. The `help:` line under it uses some words you haven't met either,
but it ends with the way out: `if x { "open" } else { "shut" }`, where `x` stands for
your bool. For this door, that is:

`let word = if open { "open" } else { "shut" }`

Here `if` doesn't run lines. Each block holds one value, and the `if` hands over
whichever one the condition picks, to be put in `word`. `word` is `"open"` when the door
is open, and `"shut"` when it isn't.

## The whole door

The finished door also has a guard. He lets Ada and Grace through without keys, and
asks everyone else for them. That uses `||` and compares strings with `==`.

```patina file=scripts/door.pta
actor Door {
    let needed = 3
    let visitor = "Pip"
    var keys = 0
    var open = false

    on start {
        if visitor == "Ada" || visitor == "Grace" {
            print("The guard waves {visitor} through.")
        } else {
            print("The guard tells {visitor} to find {needed} keys.")
        }
    }

    on tick {
        keys += 1
        if keys >= needed && !open {
            open = true
            print("Click. The door opens.")
        } else if open {
            print("The door is already open.")
        } else {
            print("Locked. You have {keys} of {needed} keys.")
        }
        let word = if open { "open" } else { "shut" }
        print("The door is {word}.")
    }
}
```

```sh
patina run learn/door --ticks 4
```

```text
The guard tells Pip to find 3 keys.
Locked. You have 1 of 3 keys.
The door is shut.
Locked. You have 2 of 3 keys.
The door is shut.
Click. The door opens.
The door is open.
The door is already open.
The door is open.
```

**Try it:** change `visitor` to `"Grace"`. The first line becomes "The guard waves Grace
through." Then try `"grace"`, with a small g: the guard doesn't know her, because
`==` compares strings letter by letter, and a small letter isn't a capital.

Patina only compares like with like. Asking whether a string is the same as a number is
a mistake it catches:

```patina file=scripts/door.pta fails=P0312
actor Door {
    let visitor = "Pip"

    on start {
        if visitor == 3 {
            print("Three?")
        }
    }
}
```

```text
scripts/door.pta:5:23 P0312 `==` compares like with like, but this is an int and the other side is a string
  scripts/door.pta:5:20: the comparison
```

## What you learned

- A **bool** is a yes-or-no value: `true` or `false`.
- `==`, `!=`, `<`, `<=`, `>` and `>=` compare two values and give a bool.
- `if` runs its block only when its **condition** is `true`. `else` runs when it isn't,
  and `else if` checks another condition in turn.
- `&&` means and, `||` means or, and `!` means not.
- A bool can't go in a slot. Choose words with an `if` that gives a value:
  `if open { "open" } else { "shut" }`.
- `=` puts a value in a box; `==` asks whether two values are the same.

Next: [Repeating: ticks, timers and loops](07-repeating.md)
