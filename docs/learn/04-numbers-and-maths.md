# Numbers and maths

In this lesson you open a small shop in the village. Your script buys apples, works out
the change, shares gold between friends, puts apples on sale at half price, and works
out how many loaves of bread the baker has time for. Along the way you learn that every
value has a kind, how Patina does sums, and what happens when a sum can't be done.

## Every value has a kind

Make a new project for the shop: a folder `learn/shop` with a `scripts` folder inside,
and a `patina.toml` like the one from lesson 2:

```toml
[package]
name = "shop"
host = "toy"
```

Then save this as `learn/shop/scripts/shop.pta`:

```patina file=scripts/shop.pta
actor Shop {
    var gold = 20
    let apple_price = 3

    on start {
        print("You have {gold} gold.")
        let apples = 4
        let cost = apples * apple_price
        gold -= cost
        print("{apples} apples cost {cost} gold. You have {gold} left.")
    }
}
```

Run it:

```sh
patina run learn/shop
```

```text
You have 20 gold.
4 apples cost 12 gold. You have 8 left.
```

`*` is how Patina writes "times", so `apples * apple_price` is 4 times 3.

Every value has a **type**: the kind of value it is. `20` is a whole number, and
`"Ada"` is words in quotes. The type matters because a box keeps the type of its first
value for life. `gold` started with a whole number, so it only ever holds whole numbers.
That way you always know what is inside a box, wherever you read it.

Here is what happens if you try to put words into `gold`:

```patina file=scripts/shop.pta fails=P0301
actor Shop {
    var gold = 20

    on start {
        gold = "lots"
    }
}
```

```text
scripts/shop.pta:5:16 P0301 `gold` must be an int, but this is a string
```

Read it the way you learned in lesson 2: line 5, column 16, code P0301. **int** is
Patina's name for a whole number. "String" is its name for words in quotes, which the
next lesson is all about. The message says: this box holds whole numbers, and you
handed it words.

## Sums and the order they happen in

Patina's sums use `+` for plus, `-` for minus and `*` for times. When a line has more
than one, `*` happens before `+` and `-`, the same as in maths class. Brackets go first
of all, so you can change the order.

A slot can hold a whole sum, not only a box's name. Patina works out the sum and puts
the answer in the slot's place.

**Try it:** add `print("{2 + 3 * 4} {(2 + 3) * 4}")` as the last line of `on start`,
and run the shop again. The last line it prints is `14 20`. The first sum does `3 * 4`
first, then adds 2. The brackets in the second make it add first.

## Sharing gold: dividing

Three friends want to share the gold that's left. Dividing whole numbers raises a
question: what is 8 shared between 3? Patina gives you two tools. `div` divides and
throws away what doesn't fit, so `8 div 3` is 2. `%` gives you what was left over, so
`8 % 3` is also 2. (Here `%` means "the remainder", not "percent".)

Add a setting for the friends, and three lines at the end of `on start` that share the
gold:

```patina file=scripts/shop.pta
actor Shop {
    var gold = 20
    let apple_price = 3
    let friends = 3

    on start {
        print("You have {gold} gold.")
        let apples = 4
        let cost = apples * apple_price
        gold -= cost
        print("{apples} apples cost {cost} gold. You have {gold} left.")
        let share = gold div friends
        let spare = gold % friends
        print("Each of {friends} friends gets {share} gold, and {spare} is left over.")
    }
}
```

```text
You have 20 gold.
4 apples cost 12 gold. You have 8 left.
Each of 3 friends gets 2 gold, and 2 is left over.
```

What about `/`? In Patina, `/` always divides exactly. `7 / 2` is `3.5`, and `10 / 2`
is `5.0`, with a point, even though it comes out whole. A number with a point is a
**float**. Because `/` always gives a float, it can't go into an int box. This is one of
the most common mistakes:

```patina file=scripts/shop.pta fails=P0304
actor Shop {
    var gold = 20

    on start {
        gold = gold / 2
    }
}
```

```text
scripts/shop.pta:5:21 P0304 `/` divides exactly, which gives a float; on ints use `div`
  help: for whole-number division, use `div` (`7 div 2` is 3)
  fix: use `div`
```

The help line tells you what to write instead: `gold = gold div 2`.

Like `*`, the dividing signs `/`, `div` and `%` happen before `+` and `-`. So
`2 + 7 div 2` is 5: first `7 div 2` makes 3, then 2 is added.

**Try it:** change `friends` to `5`. Each friend gets 1 gold, and 3 is left over.

## Numbers with a point

Tomorrow is sale day: everything costs half. Half is `0.5`, a float. Add a `sale`
setting and three lines at the end:

```patina file=scripts/shop.pta
actor Shop {
    var gold = 20
    let apple_price = 3
    let friends = 3
    let sale = 0.5

    on start {
        print("You have {gold} gold.")
        let apples = 4
        let cost = apples * apple_price
        gold -= cost
        print("{apples} apples cost {cost} gold. You have {gold} left.")
        let share = gold div friends
        let spare = gold % friends
        print("Each of {friends} friends gets {share} gold, and {spare} is left over.")
        let sale_price = apple_price * sale
        print("On sale day an apple costs {sale_price} gold.")
        print("There are no half coins, so you pay {ceil(sale_price)}.")
    }
}
```

```text
You have 20 gold.
4 apples cost 12 gold. You have 8 left.
Each of 3 friends gets 2 gold, and 2 is left over.
On sale day an apple costs 1.5 gold.
There are no half coins, so you pay 2.
```

An int times a float gives a float, so `sale_price` is `1.5`. Patina never quietly turns
a float into a whole number, because that would lose the `.5` without telling you. You
choose how to make it whole, with `ceil(sale_price)`.

`ceil(...)` is a **call**: a name followed by brackets. It asks for something to be
done with the value you put in the brackets, and gives you the answer. Patina has a few
for numbers:

- `round(2.5)` is `3`: the nearest whole number (a half goes up).
- `floor(2.7)` is `2`: always down.
- `ceil(2.1)` is `3`: always up.
- `min(3, 8, 1)` is `1`: the smallest of the values you give it. Commas go between the
  values.
- `max(3, 8)` is `8`: the largest.

Without a call, a float can't go into an int box:

```patina file=scripts/shop.pta fails=P0301
actor Shop {
    var gold = 20

    on start {
        gold = gold * 1.5
    }
}
```

```text
scripts/shop.pta:5:16 P0301 `gold` must be an int, but this is a float
  help: a float never quietly becomes an int: make it a whole number with `round(x)`, `floor(x)` or `ceil(x)`, or divide whole numbers with `div`
  fix: Round it to a whole number
```

Writing `gold = round(gold * 1.5)` works: with 20 gold, `gold` becomes 30.

**Try it:** change the last line to use `round` instead of `ceil`. You pay 2 again,
because 1.5 is a half and halves go up. Now try `floor`: you pay 1.

## Numbers with units

The baker opens for 8 minutes, and a loaf takes 90 seconds to bake. Patina lets you
write those as they are: `8min` and `90s`. A number with a unit glued to it is a
**quantity**. The units you'll use most are `ms` (thousandths of a second), `s`
(seconds), `min` (minutes), `cm` and `m` (centimetres and metres) and `deg` (degrees,
for turning).

Here is the whole shop. The baker adds two settings and three lines at the end:

```patina file=scripts/shop.pta
actor Shop {
    var gold = 20
    let apple_price = 3
    let friends = 3
    let sale = 0.5
    let open_for = 8min
    let bake_time = 90s

    on start {
        print("You have {gold} gold.")
        let apples = 4
        let cost = apples * apple_price
        gold -= cost
        print("{apples} apples cost {cost} gold. You have {gold} left.")
        let share = gold div friends
        let spare = gold % friends
        print("Each of {friends} friends gets {share} gold, and {spare} is left over.")
        let sale_price = apple_price * sale
        print("On sale day an apple costs {sale_price} gold.")
        print("There are no half coins, so you pay {ceil(sale_price)}.")
        print("The shop is open for {open_for}. A loaf bakes in {bake_time}.")
        let loaves = floor(open_for / bake_time)
        print("There is time to bake {loaves} loaves.")
    }
}
```

```text
You have 20 gold.
4 apples cost 12 gold. You have 8 left.
Each of 3 friends gets 2 gold, and 2 is left over.
On sale day an apple costs 1.5 gold.
There are no half coins, so you pay 2.
The shop is open for 480.0 s. A loaf bakes in 90.0 s.
There is time to bake 5 loaves.
```

Two things to notice. Times always print in seconds, and distances in metres, whatever
unit you wrote: `8min` prints as `480.0 s`, and `5cm` would print as `0.05 m`. And a
time divided by a time is a plain number: 480 seconds over 90 seconds is about 5.33,
and `floor` makes that 5 whole loaves.

Units are there to catch mix-ups. Seconds and metres are both numbers, but adding them
makes no sense, and Patina says so:

```patina file=scripts/shop.pta fails=P0311
actor Shop {
    let open_for = 8min
    let walk = 300m

    on start {
        print("{open_for + walk}")
    }
}
```

```text
scripts/shop.pta:6:28 P0311 `+` doesn't work on a time and a distance
  scripts/shop.pta:6:26: the operator
```

The second line points at the `+` itself. Adding two times works: `{open_for +
bake_time}` prints `570.0 s`.

The unit must touch the number. Write `8 min`, with a space, and you get this:

```text
scripts/shop.pta:6:22 P0101 expected the end of the line, found `min`
scripts/shop.pta:22:28 P0217 `floor` takes a plain number, but this is a rate
  help: make it plain first by dividing by its unit: `floor(x / 1/s)`
```

The first error is the real one: Patina read `8` as the whole value and didn't expect
another word after it. The second is a knock-on: with `open_for` now a plain `8`, the
`floor` line no longer makes sense either. Its words, "a rate" and `1/s`, describe
Patina's mix-up, not anything you wrote, so don't follow its help. When you see several
errors, fix the first and check again. The ones it caused often go away with it.

**Try it:** change `bake_time` to `2min`. The baker now has time for 4 loaves.

## When a sum fails while running

Some problems can't be seen until the script runs. What if nobody comes to share the
gold? Change `friends` to `0` and run the shop again with `patina run learn/shop`:

```text
undone: You have 20 gold.
undone: 4 apples cost 12 gold. You have 8 left.
! fault in Shop.start: scripts/shop.pta:15: `div` by zero
```

Nothing can be shared between zero friends, so `div` can't give an answer. The last
line says where it happened: in `Shop`'s `on start`, on line 15 of `shop.pta`, the
`gold div friends` line. This is a **fault**: a problem found while the script runs.
An error is found before anything runs; a fault is found on the way. When a fault
happens, the run stops at that line, and everything it changed is undone, as if it never happened. The `undone:` lines show the
prints from that run, so you can see how far it got. Undoing protects your game: it
never carries on with half a sum done and the gold in a muddle.

Change `friends` back to `3` before you go on.

## What you learned

- Every value has a **type**, and a box keeps the type of its first value.
- An **int** is a whole number; a **float** is a number with a point.
- `+`, `-` and `*` do sums; `*` happens first unless brackets say otherwise.
- `/` always gives a float. `div` divides whole numbers, and `%` gives the remainder.
- A **call** like `round(x)`, `floor(x)`, `ceil(x)`, `min(a, b)` or `max(a, b)` does
  something with values and gives you the answer.
- A **quantity** is a number with a unit, like `90s` or `3m`. Times print in seconds,
  distances in metres, and Patina won't add a time to a distance.
- A **fault** is a problem found while running. The run stops and its changes are
  undone.

Next: [Words: strings](05-words-and-strings.md)
