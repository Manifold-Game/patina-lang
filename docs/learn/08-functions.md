# Functions: recipes you name

As a script grows, the same few steps turn up again and again. In this lesson you'll run
a bakery that bakes loaves, works out prices and greets its customers. Each of those
jobs becomes a function: steps you write once, give a name, and use wherever you need
them. You'll also learn how to hand a function the values it needs, how it gives an
answer back, and how to run one by name from the terminal.

## Your first function

A **function** is a named recipe: steps you write once and use by name. You have already
used functions that come with Patina: `print`, `round` and `min` are all functions. Now
you'll make your own.

Make a project folder `learn/bakery`, with its `scripts` folder and the usual
`patina.toml`:

```toml
[package]
name = "bakery"
host = "toy"
```

Then save this as `learn/bakery/scripts/bakery.pta`:

```patina file=scripts/bakery.pta
actor Bakery {
    var loaves = 0

    fn bake() {
        loaves += 1
        print("Baked a loaf, {loaves} now")
    }

    on start {
        bake()
        bake()
    }
}
```

`fn` is short for function. `fn bake()` makes a function named `bake`. Its block is the recipe. The function is a
member of the actor, like a var or a handler, so it can use the actor's `loaves`.

Writing the recipe doesn't run it. It runs when you call it: its name followed by
brackets, `bake()`. Each call runs every line of the recipe, then the code goes on from
where the call was.

```sh
patina run learn/bakery
```

```text
Baked a loaf, 1 now
Baked a loaf, 2 now
```

A function's name follows the same rule as a var's: small letters, words joined with
`_`. You can write functions before or after the handlers that call them.

**Try it:** add a third `bake()` line to `on start`. A third line appears:
`Baked a loaf, 3 now`.

## Handing a function a value

Baking one loaf at a time is slow. A recipe can ask for a value to work with. That value
is a **parameter**: a name in the function's brackets, with its type after a colon. The
value you hand over when you call it is an **argument**.

```patina file=scripts/bakery.pta
actor Bakery {
    var loaves = 0

    fn bake() {
        loaves += 1
        print("Baked a loaf, {loaves} now")
    }

    fn bake_many(count: int) {
        for n in 1..count {
            bake()
        }
    }

    on start {
        bake()
        bake_many(2)
    }
}
```

`bake_many(count: int)` says: "this recipe needs an int, and inside it I'll call that int
`count`". The call `bake_many(2)` hands it 2, so the loop runs twice. One function can
call another: `bake_many` calls `bake`.

```text
Baked a loaf, 1 now
Baked a loaf, 2 now
Baked a loaf, 3 now
```

**Try it:** change the call to `bake_many(5)`. The bakery now ends with
`Baked a loaf, 6 now`.

## Giving back an answer

Some recipes make something and hand it back, the way `round(2.5)` hands back 3. Write
`->` and a type after the brackets to say what the function **gives back**, and
`return` to give it:

```patina file=scripts/bakery.pta
actor Bakery {
    fn price(count: int) -> int {
        return count * 3
    }

    on start {
        print("4 loaves cost {price(4)} coins")
        let total = price(2) + price(5)
        print("2 loaves and 5 loaves cost {total} coins")
    }
}
```

This is a smaller script so you can see the new part on its own; you'll put every recipe
together at the end of the lesson. Read `-> int` as "gives back an int". A loaf costs 3
coins, so `price(4)` gives back 12. You can use the answer anywhere a value fits: in a
slot, in a sum, or in a `let`.

```text
4 loaves cost 12 coins
2 loaves and 5 loaves cost 21 coins
```

`return` also ends the function at once. Any lines after it don't run.

**Try it:** make loaves cost 4 coins by changing `count * 3` to `count * 4`. The first
line becomes `4 loaves cost 16 coins`.

## More than one value: labels

A function can have several parameters, separated by commas. When you call it, every
argument after the first is written with its **label**: the parameter's name and a
colon.

```patina file=scripts/bakery.pta
actor Bakery {
    fn cost(count: int, each: int) -> int {
        return count * each
    }

    on start {
        print("2 cakes at 5 coins cost {cost(2, each: 5)} coins")
        print("3 pies at 4 coins cost {cost(3, each: 4)} coins")
    }
}
```

```text
2 cakes at 5 coins cost 10 coins
3 pies at 4 coins cost 12 coins
```

Why labels? `cost(2, 5)` doesn't tell you which number is the price. `cost(2, each: 5)`
reads almost like a sentence, and you can't mix the two numbers up. Leave a label out
and Patina tells you:

```patina file=scripts/bakery.pta fails=P0315
actor Bakery {
    fn cost(count: int, each: int) -> int {
        return count * each
    }

    on start {
        print("{cost(2, 5)}")
    }
}
```

```text
scripts/bakery.pta:7:25 P0315 This argument needs its label.
  help: Only the first argument goes without a label. Write `each: 5`.
  fix: Add each:
```

Column 25 is the `5`. The help line says what to write, and the `fix:` line names the
change, as in lesson 2.

## Default values

A parameter can have a **default value**: the value it takes when the call leaves it
out. Write it after `=`:

```patina file=scripts/bakery.pta
actor Bakery {
    fn greet(name: string, times: int = 1) {
        for n in 1..times {
            print("Welcome, {name}")
        }
    }

    on start {
        greet("Ada")
        greet("Grace", times: 2)
    }
}
```

```text
Welcome, Ada
Welcome, Grace
Welcome, Grace
```

`greet("Ada")` leaves `times` out, so it is 1. `greet("Grace", times: 2)` gives its own.

**Try it:** change the first call to `greet("Ada", times: 3)`. Ada is now welcomed three
times.

## One-line functions

When all a function does is work out one value, you can write it on one line with `=>`. Read
`=>` as "gives":

```patina file=scripts/bakery.pta
actor Bakery {
    fn price(count: int) -> int => count * 3

    fn double(number: int) -> int => number * 2

    on start {
        print("Double the price of 1 loaf: {double(price(1))}")
    }
}
```

```text
Double the price of 1 loaf: 6
```

`->` points at a type: what kind of value comes back. `=>` points at the value itself.
`double(price(1))` works from the inside out: `price(1)` is 3, and `double(3)` is 6.

## Naming a function when you run

Here is the whole bakery, every recipe together:

```patina file=scripts/bakery.pta
actor Bakery {
    var loaves = 0

    fn bake() {
        loaves += 1
        print("Baked a loaf, {loaves} now")
    }

    fn bake_many(count: int) {
        for n in 1..count {
            bake()
        }
    }

    fn price(count: int) -> int {
        return count * 3
    }

    fn cost(count: int, each: int) -> int {
        return count * each
    }

    fn double(number: int) -> int => number * 2

    fn greet(name: string, times: int = 1) {
        for n in 1..times {
            print("Welcome, {name}")
        }
    }

    fn report() -> int => loaves

    on start {
        bake()
        bake_many(2)
        print("4 loaves cost {price(4)} coins")
        print("2 cakes at 5 coins cost {cost(2, each: 5)} coins")
        print("Double the price of 1 loaf: {double(price(1))}")
        greet("Ada")
        greet("Grace", times: 2)
        let total = cost(3, each: 4)
        print("Total {total}")
    }
}
```

`report` gives back how many loaves were baked. You can ask the patina command to call
it once the run is over: write the actor's name, a dot and the function's name after
the folder.

```sh
patina run learn/bakery Bakery.report
```

```text
Baked a loaf, 1 now
Baked a loaf, 2 now
Baked a loaf, 3 now
4 loaves cost 12 coins
2 cakes at 5 coins cost 10 coins
Double the price of 1 loaf: 6
Welcome, Ada
Welcome, Grace
Welcome, Grace
Total 12
= 3
```

The last line, `= 3`, is the answer `report` gave back. That line is for whole numbers:
run a function that gives back something else, such as a string, and `patina` says what
kind of value it gave and how to print it.

**Try it:** add `fn earnings() -> int => price(loaves)` to the actor and run
`patina run learn/bakery Bakery.earnings`. The last line is `= 9`: three loaves at 3
coins each.

## Common mistakes

**Forgetting `return`.** A function that gives back a value must say which value with
`return`:

```patina file=scripts/bakery.pta fails=P0319
actor Bakery {
    fn cost(count: int, each: int) -> int {
        count * each
    }

    on start {
        print("{cost(2, each: 5)}")
    }
}
```

```text
scripts/bakery.pta:3:9 P0319 this function must give back an int
  help: a function's last value is given back with `return`
  fix: Add return
```

Write `return count * each`, or turn it into a one-line function with `=>`.

**Forgetting the brackets.** `bake` on its own names the recipe but doesn't call it:

```patina file=scripts/bakery.pta fails=P0224
actor Bakery {
    var loaves = 0

    fn bake() {
        loaves += 1
    }

    on start {
        bake
    }
}
```

```text
scripts/bakery.pta:9:9 P0224 `bake` is a function: call it with `bake()`
  fix: call `bake()`
```

**A parameter with no type.** Write `fn bake_many(count)` in the whole bakery, and the
first line of the error is:

```text
scripts/bakery.pta:9:18 P0411 `count` needs a type
```

A recipe must say what kind of value it takes: `count: int`. (The help line under it
shows a parameter from some other recipe; what matters is the colon and the type.)

## What you learned

- A **function** is a named recipe, made with `fn` and run by calling it:
  `bake()`.
- A **parameter** is a value the recipe needs, written with its type: `count: int`. The
  value you hand it is an **argument**.
- Every argument after the first carries its **label**: `cost(2, each: 5)`.
- A parameter can have a **default value**: `times: int = 1`.
- `-> int` says a function gives back an int, and `return` gives it back.
- `=>` makes a one-line function that gives one value.
- `patina run learn/bakery Bakery.report` calls a function after the run and prints its
  answer on the `=` line.

Next: [Lists: many values in one box](09-lists.md)
