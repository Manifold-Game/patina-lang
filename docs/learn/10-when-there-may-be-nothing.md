# When there may be nothing: none and ??

The last lesson ended with a puzzle: you read one item of a list, and Patina wouldn't
let you use it. In this lesson you find out why. You build a lookout tower that
watches the sea for ships. Sometimes there is a ship, and sometimes there is nothing
at all. You learn how Patina writes "nothing", how to say what to use instead, and how
to do something only when there really is a value.

## Nothing there

A list can be empty. Your backpack started with no items in it. So when you ask a
list for its first item, there may not be one.

Patina has a word for that: **none**. It means "nothing there". It is a value, like
`5` or `"Ada"`, but it stands for an empty box.

A box that might hold a string, or might hold nothing, has its own type. Patina writes
it `string?` and you read it "maybe a string". The question mark is the "maybe". A
box like that is called an **optional**: the value in it is optional, it may or may
not be there.

Lists give you three ways to ask for one item, and all three give a maybe. For a list
named `ships`:

- `ships.first` is the first item, or none if the list is empty.
- `ships.last` is the last item, or none if the list is empty.
- `ships[2]` is the item at place 2, or none if there is no place 2.

Why does Patina bother? Because a box that might be empty needs a plan. If Patina let
you use it as if it were full, your game would one day reach an empty box and go
wrong while someone is playing. Instead, Patina asks you to decide what happens,
once, while you write the code.

## Or else: `??`

Make the project folder for this lesson, `learn/lookout`, with a `scripts` folder
inside it, the same way as before. Its `patina.toml`:

```toml
[package]
name = "lookout"
host = "toy"
```

Then save this as `learn/lookout/scripts/lookout.pta`:

```patina file=scripts/lookout.pta
actor Lookout {
    var ships: [string] = []

    on start {
        let first = ships.first ?? "no ship"
        print("First in sight: {first}")
        ships.add("Swift")
        let now_first = ships.first ?? "no ship"
        print("First in sight: {now_first}")
    }
}
```

Run it:

```sh
patina run learn/lookout
```

```text
First in sight: no ship
First in sight: Swift
```

The new part is `??`. Read it "or else". `ships.first ?? "no ship"` means "the first
ship, or else the words `no ship`". The first time, the list is empty, so `first`
gets `"no ship"`. After `ships.add("Swift")`, there is a first ship, so `now_first`
gets `"Swift"`.

Notice what `??` gives you: a plain string, not a maybe. Whichever side it picks,
there is always a value, so `first` is a string you can print or ask for its length.

**Try it:** change `"no ship"` to `"only waves"` in both places and run again. The
first line now says `First in sight: only waves`. Then add `ships.add("Gull")` as
the first line of `on start`. Both lines now say `Gull`, because Gull is first in the
list.

## A common mistake: using a maybe as if it were there

You met this error at the end of the last lesson. Here it is again: this script asks
the first ship for its length without saying what to do if there is no ship.

```patina file=scripts/lookout.pta fails=P0329
actor Lookout {
    var ships: [string] = []

    on start {
        let first = ships.first
        print("{first.length} letters")
    }
}
```

```text
scripts/lookout.pta:6:17 P0329 `first` might be none.
  help: Check it first: `if let found = first { … }` runs only when there is one, and `found` is it.
```

Read it the way lesson 2 showed you. Line 6, column 17 is `first` inside the slot.
The message says `first` is a maybe, and might be empty. The help line suggests
`if let`, which is the next section. You could also fix it with `??`:
`let first = ships.first ?? "no ship"`.

## Only when there is one: `if let`

Sometimes you don't want a stand-in value. You want to do something only when there
is a real ship, and something else when there isn't. That is what **if let** is for.
Replace your script with this:

```patina file=scripts/lookout.pta
actor Lookout {
    var ships: [string] = []

    on start {
        ships.add("Swift")
        if let ship = ships.first {
            print("{ship} has {ship.length} letters on its side.")
        } else {
            print("The sea is empty.")
        }
    }
}
```

```text
Swift has 5 letters on its side.
```

`if let ship = ships.first` reads "if there is a first ship, call it `ship`". When
there is one, the block runs, and inside it `ship` is a plain string, so
`ship.length` works. When there is none, the `else` block runs instead. The name
`ship` only exists inside the first block, because only there is it sure to hold
something.

**Try it:** put `//` in front of `ships.add("Swift")` to turn it into a comment, and
run again. You see `The sea is empty.` Take the `//` away again before you go on.

## Boxes of your own that may be empty

Lists aren't the only source of maybes. You can make a var that may be empty. Say the
lookout keeps its best sighting: the most ships it has seen at once. Before its first
look, there is no best at all. That is different from a best of 0, which would mean
"I looked and saw nothing".

A var that starts as none must say what it holds when it isn't empty:

```patina file=scripts/lookout.pta
actor Lookout {
    var ships: [string] = []
    var best: int? = none

    on start {
        print("Best sighting: {best ?? 0} ships")
        ships.add("Swift")
        ships.add("Gull")
        best = ships.count
        if let b = best {
            print("Best sighting: {b} ships")
        }
    }
}
```

```text
Best sighting: 0 ships
Best sighting: 2 ships
```

`var best: int? = none` makes a box named `best` that holds "maybe an int", and puts
none in it to begin with. Later, `best = ships.count` puts a real number in. You
don't need anything special to fill a maybe: any int goes into an `int?` box.

To read it, use `??` or `if let`, the same as before.

### A common mistake: none with no type

If you leave out the type, Patina can't tell what kind of box you want:

```patina file=scripts/lookout.pta fails=P0412
actor Lookout {
    var best = none

    on start {
        print("watching")
    }
}
```

```text
scripts/lookout.pta:2:16 P0412 `best` starts as `none`, so say what it holds otherwise
  help: give it a type, `var best: Type? = none`, with `Type` what it holds when it isn't `none`, such as `int`
```

Lesson 4 said a box keeps the type of its first value. None has no type of its own, so
Patina asks you to write one. Nothing in this script puts a value in `best` yet, so the
help can't tell which type you mean: `Type` is for you to fill in. For a count of ships,
that is `var best: int? = none`.

## Leaving early when there is nothing

Sometimes the right plan for "nothing there" is to stop. `??` can do that too:

- `?? return` leaves the handler or function right away.
- `?? continue` skips to the next turn of a loop.

Here is the finished lookout. Its `on tick` leaves early when there is no ship, and
its `for` loop skips the places that have no ship:

```patina file=scripts/lookout.pta
actor Lookout {
    var ships: [string] = []
    var best: int? = none

    on start {
        let first = ships.first ?? "no ship"
        print("First in sight: {first}")
        ships.add("Swift")
        ships.add("Gull")

        if let ship = ships.first {
            print("{ship} has {ship.length} letters on its side.")
        } else {
            print("The sea is empty.")
        }

        best = ships.count
        print("Best sighting: {best ?? 0} ships")

        for place in 0 until 4 {
            let ship = ships[place] ?? continue
            print("Place {place}: {ship}")
        }
    }

    on tick {
        let newest = ships.last ?? return
        print("Tick {clock.now()}: watching {newest}")
    }
}
```

Run it for two ticks:

```sh
patina run learn/lookout --ticks 2
```

```text
First in sight: no ship
Swift has 5 letters on its side.
Best sighting: 2 ships
Place 0: Swift
Place 1: Gull
Tick 1: watching Gull
Tick 2: watching Gull
```

The loop asks for places 0, 1, 2 and 3. Only places 0 and 1 have a ship. For places 2
and 3, `ships[place]` is none, so `?? continue` skips the rest of that turn and
nothing is printed.

In `on tick`, `ships.last ?? return` gives the newest ship, or leaves the handler if
there is none.

**Try it:** put `//` in front of both `ships.add` lines and run again with
`--ticks 2`. The lookout says the sea is empty and the best sighting is 0 ships. The
loop prints no places, and the ticks print nothing at all: each one returns on its
first line.

## Asking a maybe for a part: `?.`

Lesson 5 showed you the dot: `name.length`. On a maybe, use `?.` instead. It asks the
value for a part if there is a value, and gives none if there isn't. So
`ships.first?.length` is "maybe an int": the first ship's length, or none.

Add this line to the end of `on start` to try it:
`print("Letters: {ships.first?.length ?? 0}")`. It prints `Letters: 5`. With the
`ships.add` lines turned off, it prints `Letters: 0`.

## Comparing a maybe

You can ask whether a maybe is empty with `==` and `!=`:
`if ships.last == none { print("Nothing out there.") }` works.

Comparing a maybe with a number doesn't:

```patina file=scripts/lookout.pta fails=P0903
actor Lookout {
    var best: int? = none

    on start {
        if best == 3 {
            print("three ships")
        }
    }
}
```

```text
scripts/lookout.pta:5:17 P0903 `==` doesn't compare values of type `int?`
  help: `best` may be none: say what to use then, as in `(best ?? 0) == 3`, or check first with `if let b = best { … }`, then use `b`
  fix: use 0 when it is none
```

Patina won't guess whether an empty box counts as 3, so the help offers both ways to
decide: `(best ?? 0) == 3` treats an empty box as 0, and `if let b = best` compares only
when there is a value. Adding works the same way: `best + 1` is refused, while
`(best ?? 0) + 1` is fine.

## What you learned

- **none** means nothing there.
- `int?` is an **optional**, read "maybe an int": a box that may be empty. A var that
  starts as none says its type: `var best: int? = none`.
- `list.first`, `list.last` and `list[place]` give maybes.
- `??` means "or else": `ships.first ?? "no ship"`.
- `?? return` leaves a handler early; `?? continue` skips a loop's turn.
- `if let ship = ships.first { … } else { … }` runs a block only when there is a
  value, and names it.
- `?.` asks a maybe for one of its parts.
- `== none` and `!= none` check for an empty box; to compare with a number, decide
  what empty means first.

Next: [Your own kinds of thing: structs and enums](11-your-own-kinds-of-thing.md)
