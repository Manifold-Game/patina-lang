# Slime Hunt: putting it together

This is the last lesson of the track, and you make a whole game. A hero walks into a
swamp full of slimes. Each second the hero fights: small slimes are weak, big ones
bite hard, and now and then a slime king turns up. When the hero's health runs out,
the game counts the score. On the way you meet two new things, dice and a score the
game remembers between runs. Everything else is what you already know: structs,
enums, lists, maybes, functions, timers, ifs and loops.

## Plan before you type

A game comes together faster once you know what it needs. Before any code, answer three
questions in plain words.

**What happens?** Every second, if there is no slime, one appears. The hero hits it.
If the slime survives, it bites back. When the hero's health reaches 0, the hero
flees and the hunt is over.

**What kinds of thing are there?** Slimes. A slime has a kind and some health. The
kinds are a fixed set:

| Kind | Health | Bite | Points |
|---|---|---|---|
| small | 3 | 1 | 1 |
| big | 6 | 3 | 5 |
| king | 12 | 6 | 20 |

A fixed set of choices is an enum, and a thing with named parts is a struct.

**What does the game keep between ticks?** The hero's health, the slime being fought
(maybe none), the kinds of slime popped so far, and whether the hunt is over.

Each answer turns into code. That is the plan.

## Rolling dice: random

A game needs surprises. **random** is a call that picks a value for you:

- `random(in: 1..6)` picks a whole number from 1 to 6, both ends included, like a die.
- `random(from: colours)` picks one item from the list `colours`.

Make the project folder `learn/slime-hunt` with a `scripts` folder inside, and its
`patina.toml`:

```toml
[package]
name = "slime-hunt"
host = "toy"
```

Try the dice first. Save this as `learn/slime-hunt/scripts/hunt.pta`:

```patina file=scripts/hunt.pta
actor Hunt {
    on start {
        print("You roll a {random(in: 1..6)}.")
        print("You roll a {random(in: 1..6)}.")
        let colours = ["green", "blue", "purple"]
        print("The slime is {random(from: colours)}.")
    }
}
```

```sh
patina run learn/slime-hunt
```

```text
You roll a 2.
You roll a 3.
The slime is purple.
```

Run it again. You get the same rolls. The toy's dice are fixed by the
script: the same script rolls the same numbers every time. That helps while you
build, because a bug you saw once shows up again on the next run. Change the script,
even by one blank line, and the dice change. So if your numbers in this lesson differ
from the ones shown, check your script against the lesson's, line for line.

### A common mistake: a list with no name

`random(from:)` wants a list you have named, not one written inside the brackets:

```patina file=scripts/hunt.pta fails=P0955
actor Hunt {
    on start {
        print("The slime is {random(from: ["green", "blue"])}.")
    }
}
```

```text
scripts/hunt.pta:3:43 P0955 `random(from:)` takes a list by its name: a local, a var or a setting
  help: name it first: `let trees = …`, then `random(from: trees)`
```

The help shows the fix: put the list in a `let` first, as the dice script does.

## Step 1: the swamp makes slimes

Now the game itself, starting with the slimes. Replace the dice script with this:

```patina file=scripts/hunt.pta
enum Kind { small, big, king }

struct Slime {
    kind: Kind
    health: int
}

actor Hunt {
    fn spawn() -> Slime {
        let roll = random(in: 1..10)
        if roll <= 6 {
            return Slime(kind: .small, health: 3)
        } else if roll <= 9 {
            return Slime(kind: .big, health: 6)
        }
        return Slime(kind: .king, health: 12)
    }

    on every 1s {
        let s = spawn()
        print("A {s.kind} slime appears with {s.health} health.")
    }
}
```

```sh
patina run learn/slime-hunt --ticks 50
```

```text
A Big slime appears with 6 health.
A Small slime appears with 3 health.
A Small slime appears with 3 health.
A King slime appears with 12 health.
A Small slime appears with 3 health.
```

`spawn` rolls a number from 1 to 10. A roll of 1 to 6 makes a small slime, 7 to 9 a
big one, and only a 10 makes a king. So small slimes are common and kings are rare:
1 roll in 10. The timer runs every second, and 50 ticks is 5 seconds, so five
slimes appear.

## Step 2: the fight

Here is the whole game. Replace your script with it, exactly as written:

```patina file=scripts/hunt.pta
enum Kind { small, big, king }

struct Slime {
    kind: Kind
    health: int
}

actor Hunt {
    var hero = 20
    var slime: Slime? = none
    var defeated: [Kind] = []
    var over = false

    fn spawn() -> Slime {
        let roll = random(in: 1..10)
        if roll <= 6 {
            return Slime(kind: .small, health: 3)
        } else if roll <= 9 {
            return Slime(kind: .big, health: 6)
        }
        return Slime(kind: .king, health: 12)
    }

    fn bite(kind: Kind) -> int {
        return match kind {
            .small => 1
            .big => 3
            .king => 6
        }
    }

    fn points(kind: Kind) -> int {
        return match kind {
            .small => 1
            .big => 5
            .king => 20
        }
    }

    on start {
        print("The hunt begins. You have {hero} health.")
    }

    on every 1s {
        if over {
            return
        }
        let s = slime ?? spawn()
        if slime == none {
            print("A {s.kind} slime appears.")
        }
        let hit = random(in: 1..4)
        let left = s.health - hit
        if left <= 0 {
            print("You hit for {hit}. The {s.kind} slime pops.")
            defeated.add(s.kind)
            slime = none
            return
        }
        slime = Slime(kind: s.kind, health: left)
        hero -= bite(s.kind)
        print("You hit for {hit}; it bites back. You have {hero} health.")
        if hero <= 0 {
            print("You flee the swamp.")
            over = true
        }
    }

    fn score() -> int {
        var total = 0
        for kind in defeated {
            total += points(kind)
        }
        print("{defeated.count} slimes popped.")
        return total
    }
}
```

Run it for 300 ticks, which is 30 seconds of game time, and ask for the score at the
end:

```sh
patina run learn/slime-hunt Hunt.score --ticks 300
```

```text
The hunt begins. You have 20 health.
A Small slime appears.
You hit for 3. The Small slime pops.
A Big slime appears.
You hit for 1; it bites back. You have 17 health.
You hit for 3; it bites back. You have 14 health.
You hit for 2. The Big slime pops.
A Big slime appears.
You hit for 4; it bites back. You have 11 health.
You hit for 1; it bites back. You have 8 health.
You hit for 1. The Big slime pops.
A Small slime appears.
You hit for 4. The Small slime pops.
A Small slime appears.
You hit for 2; it bites back. You have 7 health.
You hit for 2. The Small slime pops.
A Big slime appears.
You hit for 2; it bites back. You have 4 health.
You hit for 1; it bites back. You have 1 health.
You hit for 4. The Big slime pops.
A Big slime appears.
You hit for 2; it bites back. You have -2 health.
You flee the swamp.
6 slimes popped.
= 18
```

Every part of this is something you have learned. Walk through the timer, one round
of the fight:

- `if over { return }`: once the hunt is over, each later round leaves at once.
  `return` in a handler leaves the handler, the same as in a function.
- `let s = slime ?? spawn()`: the slime being fought, or else a new one. `??` works
  with any value on its right, a function's answer included.
- `if slime == none`: if there was no slime before, `s` is new, so announce it.
- `let left = s.health - hit`: what the slime has left after your hit.
- If `left` is 0 or less, the slime pops: its kind goes in the `defeated` list and
  `slime` becomes none, so a new one appears next second.
- Otherwise the slime is changed whole, the struct way: a new `Slime` with the same
  kind and less health. Then it bites, and `bite` uses a `match` to say how hard.

`score` is run the way lesson 8 ran `Bakery.report`: after the ticks, the patina
command calls it and prints its answer on the `=` line. It adds up `points` for every
kind in `defeated`, so the answer is `= 18`.

**Try it:** change `var hero = 20` to `var hero = 40` and run again. A tougher hero
lasts longer: this run ends with `7 slimes popped.` and `= 23`. Put it back to 20.
Then try a fourth kind of slime: add `giant` to the cases of `Kind` and run
`patina check learn/slime-hunt`. Patina points at both matches (P0712), because each
now misses `.giant`. Give the giant a bite and some points, and a roll in `spawn` that
makes one.

## A score the game remembers: saved

Each run starts again from the beginning: `hero` is 20, `defeated` is empty. That is
what a var does. But games like to remember a best score. A **saved** var is a var
the game keeps between runs.

Make two changes. First, add `saved var best = 0` on a new line under
`var over = false`. Second, in `score`, after the line that prints how many slimes
popped, keep the best: if `total` is bigger than `best`, put `total` in `best`. Then
print the best. Here is the whole script with both changes, so you can check yours
line for line:

```patina file=scripts/hunt.pta
enum Kind { small, big, king }

struct Slime {
    kind: Kind
    health: int
}

actor Hunt {
    var hero = 20
    var slime: Slime? = none
    var defeated: [Kind] = []
    var over = false
    saved var best = 0

    fn spawn() -> Slime {
        let roll = random(in: 1..10)
        if roll <= 6 {
            return Slime(kind: .small, health: 3)
        } else if roll <= 9 {
            return Slime(kind: .big, health: 6)
        }
        return Slime(kind: .king, health: 12)
    }

    fn bite(kind: Kind) -> int {
        return match kind {
            .small => 1
            .big => 3
            .king => 6
        }
    }

    fn points(kind: Kind) -> int {
        return match kind {
            .small => 1
            .big => 5
            .king => 20
        }
    }

    on start {
        print("The hunt begins. You have {hero} health.")
    }

    on every 1s {
        if over {
            return
        }
        let s = slime ?? spawn()
        if slime == none {
            print("A {s.kind} slime appears.")
        }
        let hit = random(in: 1..4)
        let left = s.health - hit
        if left <= 0 {
            print("You hit for {hit}. The {s.kind} slime pops.")
            defeated.add(s.kind)
            slime = none
            return
        }
        slime = Slime(kind: s.kind, health: left)
        hero -= bite(s.kind)
        print("You hit for {hit}; it bites back. You have {hero} health.")
        if hero <= 0 {
            print("You flee the swamp.")
            over = true
        }
    }

    fn score() -> int {
        var total = 0
        for kind in defeated {
            total += points(kind)
        }
        print("{defeated.count} slimes popped.")
        if total > best {
            best = total
        }
        print("Best ever: {best} points.")
        return total
    }
}
```

Run the game again. Because the script changed, the dice change too, and the fight
goes differently. The end of the output is:

```text
You hit for 2; it bites back. You have 0 health.
You flee the swamp.
10 slimes popped.
Best ever: 26 points.
= 26
store Hunt--version = 1
store Hunt.best = 26
```

The last two lines are new. They show the toy's **store**: what it keeps for the next
run. `Hunt.best = 26` is your saved var. `Hunt--version` is the toy's own note about
the shape of what it stored; you can leave it alone.

Now prove that it remembers. Change `var hero = 20` to `var hero = 10` and run again.
The weaker hero scores less, but the best score stays. The end of the output:

```text
5 slimes popped.
Best ever: 26 points.
= 13
store Hunt--version = 1
store Hunt.best = 26
```

To start over with nothing remembered, add `--fresh` to the command:

```sh
patina run learn/slime-hunt Hunt.score --ticks 300 --fresh
```

With the hero at 10, that run ends `Best ever: 13 points.`, because the old best was
forgotten first. A `saved` var doesn't have to be a whole number: the toy also keeps
decimals, distances, true or false, and text, so `saved var champion = "nobody"` would
remember a name.

This is what lesson 1's counter did. Look back at its script: `saved var count = 0`
is why it started at 3 on its second run. You can now read every line of it. The one
you haven't met, `console.print(…)`, is another way the toy offers to write a line,
the same as `print(…)`.

## The toy, and other hosts

The toy has been your playground for this whole track. In the book, a program that
runs Patina scripts is called a **host**. The toy is one host: small, with no pictures, made for learning and testing. **Manifold**, a
game engine (a program a whole game is built on, with a world, players and
graphics), is another. The language is the same on both: vars, functions, structs,
enums and matches all work the same way.

Each host has its own word for the thing you have been calling an actor. The book
calls all of them **units**. On the toy a unit is an actor; Manifold has words of its
own. When the book says "unit", think "actor".

## Where next

You can now read and write real Patina. The next step is
[the Patina book](../book/introduction.md), written for people who already program,
which you now do.

1. Skim the book's [Introduction](../book/introduction.md).
2. Skip the setup in [Getting started](../book/getting-started.md): you have done it.
3. Read [Units and state](../book/units-and-state.md). It uses actors, vars, settings,
   handlers, functions, `saved`, lists and `??`: every one of them is in this track,
   so it is a good first chapter to test yourself on.
4. Then carry on from [Values and types](../book/values-and-types.md), in order.

When you want to make things for a real game, Manifold's docs at
[docs.manifold.quest](https://docs.manifold.quest/) show how to make **mods** with
Patina: packs of scripts and other files that add to a game or change it.

## What you learned

- Plan a game in plain words first: what happens, what kinds of thing there are, and
  what the game keeps.
- `random(in: 1..6)` rolls a number; `random(from: colours)` picks from a named list.
  The same script rolls the same numbers each run.
- `return` leaves a handler early.
- A **saved** var is kept between runs; the `store` lines show what was kept, and
  `--fresh` starts over.
- A **host** runs Patina scripts: the toy is one, Manifold is another. The book calls
  an actor a **unit**.

Next: [the Patina book](../book/introduction.md), starting with its
[Introduction](../book/introduction.md), then [Units and state](../book/units-and-state.md).
