# Boxes that remember: vars and lets

So far your code has printed the same words every time. In this lesson you'll make a
piggy bank that remembers how many coins it holds, and saves a little more on every
tick. You'll learn how code keeps a value in a named box, changes it, and puts it into a
printed line, and which boxes keep their value and which start again.

## A box with a label: var

A **value** is one piece of information, like `5` or `"Ada"`. To remember a value, you
put it in a box and give the box a label. In Patina that box is a **var**.

Make a new project, `learn/piggy-bank`. Make its folders the way you did in the last
lesson, and give it a `patina.toml`:

```toml
[package]
name = "piggy-bank"
host = "toy"
```

Then write `learn/piggy-bank/scripts/bank.pta`:

```patina file=scripts/bank.pta
actor PiggyBank {
    var coins = 0

    on start {
        print("The bank holds {coins} coins.")
        coins = 10
        print("Now it holds {coins} coins.")
    }
}
```

Run it:

```sh
patina run learn/piggy-bank
```

```text
The bank holds 0 coins.
Now it holds 10 coins.
```

`var coins = 0` makes a box labelled `coins` and puts `0` in it.

Then `coins = 10` puts `10` in the box, in place of the `0`. Read `=` as "put this value
in the box". It isn't a question and it doesn't mean "is equal to": it is an order.

Inside the quotes, `{coins}` is a **slot**. When the line is printed, the value in the
box goes in the slot's place. That's why the same words printed `0` the first time and
`10` the second: the box had changed.

**Try it:** change `coins = 10` to `coins = 250` and run again. The second line now says
`Now it holds 250 coins.`

## Adding and taking away: += and -=

A piggy bank mostly changes by adding a few coins or taking a few out. Patina has a
short way to write that. Add these lines to the end of `on start`:

```patina file=scripts/bank.pta
actor PiggyBank {
    var coins = 0

    on start {
        print("The bank holds {coins} coins.")
        coins = 10
        print("Now it holds {coins} coins.")
        coins += 3
        print("Add 3, and it holds {coins} coins.")
        coins -= 1
        print("Take 1 out, and it holds {coins} coins.")
    }
}
```

```text
The bank holds 0 coins.
Now it holds 10 coins.
Add 3, and it holds 13 coins.
Take 1 out, and it holds 12 coins.
```

`coins += 3` means "add 3 to what is in the box". `coins -= 1` means "take 1 away". The
box keeps the new value.

**Try it:** add `coins++` as the last line of `on start`, to add one, and check. Patina
doesn't have `++`, and its error says what to write instead:

```text
scripts/bank.pta:12:14 P0101 there is no `++` in Patina: write `+= 1` to step a var
```

Change it to `coins += 1`, and the script runs again.

## Settings that never change: let

Now make the bank save on its own. Every tick, it should put in some pocket money. The
amount of pocket money stays the same for the whole game, so it goes in a different kind
of box.

Replace the whole script with this:

```patina file=scripts/bank.pta
actor PiggyBank {
    let pocket_money = 5
    var coins = 0

    on start {
        print("The bank holds {coins} coins.")
    }

    on tick {
        coins += pocket_money
        print("Saved {pocket_money}. The bank holds {coins} coins.")
    }
}
```

```text
The bank holds 0 coins.
Saved 5. The bank holds 5 coins.
Saved 5. The bank holds 10 coins.
Saved 5. The bank holds 15 coins.
```

A **let** is a name for a value that never changes. When a let belongs to an actor, as
`pocket_money` does, it is called a **setting**: a number you choose once, which the
rest of the code reads.

Why have both? A setting tells you, and anyone reading your code, that this number is
fixed. And if you later want more pocket money, you change one line at the top, not
every place that uses it.

`coins += pocket_money` adds whatever is in `pocket_money`. A box's label works anywhere
its value would.

**Try it:** run with `--ticks 5`. The bank ends at 25 coins. Then change the setting to
`let pocket_money = 2` and run again: it saves 2 a tick, ending at 6 with three ticks.

### A common mistake: changing a setting

Say you want the pocket money to go up by one each tick. You might write this:

```patina file=scripts/bank.pta fails=P0323
actor PiggyBank {
    let pocket_money = 5
    var coins = 0

    on start {
        print("The bank holds {coins} coins.")
    }

    on tick {
        pocket_money += 1
        coins += pocket_money
        print("Saved {pocket_money}. The bank holds {coins} coins.")
    }
}
```

```text
scripts/bank.pta:10:9 P0323 `pocket_money` is a setting: code reads it but can't change it
  scripts/bank.pta:2:9: the setting
  help: make it a `var` if it changes while the game runs
```

The first line says where the problem is (line 10) and what it is. The second line
points to where the setting was made, line 2, so you can find it. The `help:` line gives
the way out: if a value has to change, make it a `var`. Change `let` to `var` on line 2,
and it runs:

```text
The bank holds 0 coins.
Saved 6. The bank holds 6 coins.
Saved 7. The bank holds 13 coins.
Saved 8. The bank holds 21 coins.
```

Change it back to `let pocket_money = 5` and take out the `pocket_money += 1` line before
you go on.

## Members and locals

Everything you've put in the actor so far, its vars, its lets and its handlers,
belongs to the actor. Those parts are called its **members**. A var that is a member
keeps its value for as long as the game runs. That's why `coins` kept growing from one
tick to the next.

You can also make a var inside a handler. That's called a **local**. A local exists only
while that handler's code runs, and starts again from the top next time.

Say that each tick, you also find a coin on the street. Add three lines at the start of
`on tick`:

```patina file=scripts/bank.pta
actor PiggyBank {
    let pocket_money = 5
    var coins = 0

    on start {
        print("The bank holds {coins} coins.")
    }

    on tick {
        var found = 0
        found += 1
        print("Found {found} coin on the street.")
        coins += pocket_money
        print("Saved {pocket_money}. The bank holds {coins} coins.")
    }
}
```

```text
The bank holds 0 coins.
Found 1 coin on the street.
Saved 5. The bank holds 5 coins.
Found 1 coin on the street.
Saved 5. The bank holds 10 coins.
Found 1 coin on the street.
Saved 5. The bank holds 15 coins.
```

`coins` grows, but `found` is 1 every time. Each tick, `var found = 0` makes a brand-new
box holding 0, and the old one is gone. A member is like a box kept on a shelf; a local
is like a sticky note you write, use, and throw away.

**Try it:** cut the whole line `var coins = 0` out of the actor and paste it into `on tick`,
as its first line. Check, and you get an error:

```text
scripts/bank.pta:5:32 P0203 there is nothing called `coins` here
```

`coins` is now a local of `on tick`, so `on start` can't see it. Delete the `print` line
in `on start` and run again. Every tick now says `Saved 5. The bank holds 5 coins.`,
because the box starts again at 0 each time. When you're done, put `var coins = 0` back in the actor
and the `print` line back in `on start`.

A local can be a `let` too, for a value that won't change while that code runs. Like a
setting, it can't be changed. Write `let gift = 3` in a handler, then `gift = 4` on the
next line, and `patina` says `` P0309 `gift` can't change: only a `var` can ``. Take
both lines out again before you go on.

## Naming things

Labels for vars and lets start with a small letter. When a name is more than one word,
join the words with `_`, as in `pocket_money`. Names can't have spaces in them.

**Try it:** in your bank, change `let pocket_money = 5` to `let pocket money = 5`, with a
space, and check. You get three errors:

```text
scripts/bank.pta:2:16 P0101 expected the end of the line, found `money`
scripts/bank.pta:13:18 P0203 there is nothing called `pocket_money` here
scripts/bank.pta:14:23 P0203 there is nothing called `pocket_money` here
```

Only the first is the real mistake: Patina read `pocket` as the name and didn't expect
another word after it. The other two follow from it, because now nothing is called
`pocket_money`. When you see several errors, fix the first one and check again; the
others often go away with it. Put the `_` back before you go on.

Starting a name with a capital letter breaks the other rule:

```patina file=scripts/bank.pta fails=P0405
actor PiggyBank {
    var Coins = 0
}
```

```text
scripts/bank.pta:2:9 P0405 values and fields start with a small letter: `Coins`
  fix: rename it `coins`
```

You'll meet fields in lesson 11; for now, read "values and fields" as "names of vars and
lets". The `fix:` line gives the name to use.

A local can't have the same name as a member either:

```patina file=scripts/bank.pta fails=P0202
actor PiggyBank {
    var coins = 0

    on start {
        let coins = 3
        print("The bank holds {coins} coins.")
    }
}
```

```text
scripts/bank.pta:5:13 P0202 `coins` already belongs to `PiggyBank`.
  scripts/bank.pta:2:9: the member
  help: A local can't reuse a member's name, so it's always clear which one you mean: rename the local.
```

Two boxes with one label would be confusing, so Patina asks you to pick another name.

Typing a name slightly wrong is the most common mistake of all. Patina often guesses
what you meant:

```patina file=scripts/bank.pta fails=P0203
actor PiggyBank {
    var coins = 0

    on start {
        print("The bank holds {coin} coins.")
    }
}
```

```text
scripts/bank.pta:5:32 P0203 there is nothing called `coin` here
  help: did you mean `coins`?
  fix: change it to `coins`
```

## What you learned

- A value is one piece of information. A var is a labelled box whose value can change.
- `=` puts a value in a box. `+=` adds to it and `-=` takes away.
- A slot, `{coins}`, puts a box's value into a printed line.
- A let is a value that never changes; in an actor, it is called a setting.
- Members belong to the actor and keep their values. Locals live inside a handler and
  start again each time it runs.
- Names start with a small letter, and words are joined with `_`.

Next: [Numbers and maths](04-numbers-and-maths.md)
