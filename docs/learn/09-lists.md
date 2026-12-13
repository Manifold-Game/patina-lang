# Lists: many values in one box

So far each var has held one value. A backpack holds many things, and a game is full of
"many": many coins, many enemies, many items. In this lesson you'll pack a backpack. You'll
put things in, take things out, look for something, and print what's inside. On the way
you'll learn how to keep many values in one box, and how to go through them one by one.

## Making a list

A **list** is many values kept in order, in one box. You write one with square brackets
and commas: `[12, 40, 7]` is a list of three ints. Each value in a list is an **item**.

Make a project folder `learn/backpack`, with its `scripts` folder and the usual
`patina.toml`:

```toml
[package]
name = "backpack"
host = "toy"
```

Then save this as `learn/backpack/scripts/backpack.pta`:

```patina file=scripts/backpack.pta
actor Backpack {
    var items: [string] = []

    on start {
        items.add("rope")
        items.add("lamp")
        items.add("apple")
        print("The backpack holds {items.count} items:")
        for item in items {
            print("- {item}")
        }
    }
}
```

```sh
patina run learn/backpack
```

```text
The backpack holds 3 items:
- rope
- lamp
- apple
```

Here's what's new, line by line:

- `[]` is an empty list. The backpack starts with nothing in it.
- `: [string]` is the list's type, read "a list of strings". Every item in it must be a
  string. A list's type is its items' type in square brackets, so a list of ints is
  `[int]`.
- `items.add("rope")` puts an item at the end of the list. The dot works as it did for
  strings in lesson 5, and `add` is a function that comes with every list: you call it
  with brackets and hand it the item.
- `items.count` is how many items the list holds. Like a string's `length`, it has no
  brackets: it is something you read, not a job you ask for.
- `for item in items` runs its block once for each item, in order. It works like the
  `for` loops from lesson 7, with the list's items in place of a range's numbers. Each
  turn, `item` holds the next one.

**Try it:** add `items.add("blanket")` after the apple. The count becomes 4, and
`- blanket` is printed last.

## Why an empty list needs its type

Patina works out a var's type from its first value. When the first value is `[]`, there
is nothing to look at, so Patina asks you to say:

```patina file=scripts/backpack.pta fails=P0412
actor Backpack {
    var items = []

    on start {
        items.add("rope")
    }
}
```

```text
scripts/backpack.pta:2:17 P0412 `items` starts empty, so say what it holds
  help: give it a type: `var names: [string] = []`
```

A list that starts with items needs no type: `var pouches = [12, 40, 7]` is an `[int]`,
because its first items are ints.

Because a list keeps one type, Patina catches the wrong kind of item before the game
runs. `items.add(3)` on this backpack gives
`P0301 the item must be a string, but this is an int`.

## Looking inside, adding to the front, taking out

```patina file=scripts/backpack.pta
actor Backpack {
    var items: [string] = []

    on start {
        items.add("rope")
        items.add("lamp")
        items.add("apple")
        if items.contains("lamp") {
            print("You can see in the dark.")
        }
        items.insert("map", at: 0)
        items.remove(at: 1)
        print("The backpack holds {items.count} items:")
        for item in items {
            print("- {item}")
        }
    }
}
```

```text
You can see in the dark.
The backpack holds 3 items:
- map
- lamp
- apple
```

`items.contains("lamp")` is a bool: true when the list holds that item. That makes it a
good condition for an `if`.

Every item has a **place**, its position in the list. Places count from 0, not 1: the
first item is at place 0, the second at place 1, and so on. That's why
`insert("map", at: 0)` puts the map at the very front. After it, the list is:

| place | item  |
|-------|-------|
| 0     | map   |
| 1     | rope  |
| 2     | lamp  |
| 3     | apple |

So `remove(at: 1)` takes out the rope, and everything after it moves up one place.

`at:` is a label, as in lesson 8. Here even the first argument has one: `remove` is made
that way so a place can't be mistaken for an item. Writing `items.remove(1)` is an
error, and Patina points you to `remove(at: 0)`.

**Try it:** change `remove(at: 1)` to `remove(at: 0)`. Now the map goes, and the rope
is back in the list.

## Changing one item

You can also put a new value in one place. Write the list's name, the place in square
brackets, and `=`. Here a list of coin pouches is added up with a loop, then one pouch is
changed:

```patina file=scripts/backpack.pta
actor Backpack {
    var pouches = [12, 40, 7]

    on start {
        var total = 0
        for coins in pouches {
            total += coins
        }
        print("{pouches.count} pouches hold {total} coins")
        pouches[1] = 41
        total = 0
        for coins in pouches {
            total += coins
        }
        print("Now they hold {total} coins")
    }
}
```

```text
3 pouches hold 59 coins
Now they hold 60 coins
```

`pouches[1] = 41` replaces the item at place 1, the 40, with 41. The other pouches stay
as they were.

**Try it:** change `pouches[1] = 41` to `pouches[0] = 0`. The second line becomes
`Now they hold 47 coins`.

## Printing a whole list

It's tempting to put the whole list in a slot:

```patina file=scripts/backpack.pta fails=P0328
actor Backpack {
    var items: [string] = []

    on start {
        items.add("rope")
        print("Packed: {items}")
    }
}
```

```text
scripts/backpack.pta:6:25 P0328 text shows ints, floats, quantities, strings, enum cases, angles, moments and times of day, but this is a [string]
  help: show the parts of it that text takes
```

The message is long, so read it from the end: "this is a `[string]`", a whole list, and
a slot can't show one. ("text" is Patina's kind of words shown to players, which the book explains,
and you won't need most of the other kinds in that list in this track.) The help line
says to show the parts: the items, one at a time.

You've already seen one way: a `for` loop that prints each item. To get everything on
one line, build the line in a var, item by item. A function is a good home for that
recipe. Here is the whole backpack:

```patina file=scripts/backpack.pta
actor Backpack {
    var items: [string] = []

    fn contents() -> string {
        var line = ""
        for item in items {
            line = "{line}{item} "
        }
        return line
    }

    on start {
        items.add("rope")
        items.add("lamp")
        items.add("apple")
        print("Packed: {contents()}")
        items.insert("map", at: 0)
        print("Packed: {contents()}")
        items.remove(at: 0)
        items.remove(at: 0)
        print("Packed: {contents()}")
    }
}
```

```text
Packed: rope lamp apple 
Packed: map rope lamp apple 
Packed: lamp apple 
```

`line` starts as `""`, a string with nothing in it. Each turn puts the old line, the
item and a space into a new string, and stores that back in `line`. (So each line ends
with a space you can't see.)

**Try it:** a list that is a member keeps its items from one tick to the next, like any
member var. Add this `on tick` handler to your whole backpack, after `on start`'s closing
`}`. It packs a stone on every tick:

```patina file=scripts/backpack.pta
actor Backpack {
    var items: [string] = []

    fn contents() -> string {
        var line = ""
        for item in items {
            line = "{line}{item} "
        }
        return line
    }

    on start {
        items.add("rope")
        items.add("lamp")
        items.add("apple")
        print("Packed: {contents()}")
        items.insert("map", at: 0)
        print("Packed: {contents()}")
        items.remove(at: 0)
        items.remove(at: 0)
        print("Packed: {contents()}")
    }

    on tick {
        items.add("stone")
        print("Tick {clock.now()}: {items.count} items")
    }
}
```

After the three `Packed:` lines, the backpack gets heavier every tick. The count starts
from the two items `on start` left:

```text
Tick 1: 3 items
Tick 2: 4 items
Tick 3: 5 items
```

## A common mistake: a place that isn't there

Places go from 0 to one less than the count. A list of three items has places 0, 1 and
2, and no place 3:

```patina file=scripts/backpack.pta
actor Backpack {
    var items: [string] = []

    on start {
        items.add("rope")
        items.add("lamp")
        items.add("apple")
        print("Packing a map...")
        items[3] = "map"
        print("Packed the map.")
    }
}
```

`patina check` finds nothing wrong, because the list's count is only known while the
game runs. Running it gives a fault:

```text
undone: Packing a map...
! fault in Backpack.start: scripts/backpack.pta:9: the list has no item at that place: its places count from 0 to one less than its count
```

As in lesson 4, a fault stops the run and undoes what it did. The first line shows that
the print before the fault was undone too. To put the map at the end, use
`items.add("map")`.

## Reading one item

You can change `items[1]`, so you might expect to read it the same way. Try it:

```patina file=scripts/backpack.pta fails=P0329
actor Backpack {
    var items: [string] = []

    on start {
        items.add("rope")
        let first = items[0]
        print("The first item has {first.length} letters")
    }
}
```

```text
scripts/backpack.pta:7:36 P0329 `first` might be none.
  help: Check it first: `if let found = first { … }` runs only when there is one, and `found` is it.
```

Patina refuses. The help line uses words from the next lesson, `none` and `if let`; for
now, read "might be none" as "might be nothing". The list could be empty, and then there
would be no item at place 0. So
reading a place doesn't give you an item. It gives you "maybe an item", and Patina wants
you to decide what happens when there isn't one. That's what the next lesson is about.

## What you learned

- A **list** keeps many values in order: `[12, 40, 7]`. Each value is an **item**.
- A list's type is its items' type in square brackets, like `[string]`. An empty list,
  `[]`, needs its type written out.
- `add`, `insert(at:)` and `remove(at:)` put items in and take them out; `count` says how
  many there are; `contains` says whether one is there.
- **Places** count from 0. `pouches[1] = 41` replaces the item at place 1.
- `for item in items` goes through a list one item at a time.
- A whole list can't go in a slot: loop over it, or build a line from its items.
- A place past the end is a fault, and reading one item gives "maybe an item".

Next: [When there may be nothing: none and ??](10-when-there-may-be-nothing.md)
