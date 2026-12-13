# Coming from Rust

Patina reads like Rust on purpose, so much of your Rust carries over. This page shows
what does, and the five places where Rust habits lead you wrong. It also lists what
Patina leaves out, and says when to write a Rust mod instead.

## Who this page is for

You write Rust: a Bevy game, an engine, tools, or Rust at work. You know structs,
enums, `match`, traits, generics, `Option` and `Result`. You also know the borrow
checker, and you may expect to fight it here. You won't: Patina has none.

The examples run on the **toy host**, the small test host this book uses. Its words are
`actor` for a unit of game logic, `on tick`, `saved`, `sole`, `print(…)` and
`clock.now()`. [Getting started](getting-started.md) sets it up. The Bevy host writes
`script` and `on update` for the same ideas; the [Hosts](hosts.md) chapter shows how to
read each host's words.

## What carries over

| Rust | Patina | Notes |
|---|---|---|
| `let x = 3;` | `let x = 3` | a newline ends a statement |
| `let mut x = 3;` | `var x = 3` | `let mut` is a syntax error |
| `fn f(a: i64) -> i64 { … }` | `fn f(a: int) -> int { … }` | a `{ }` body gives its result with `return` |
| `fn f(a: i64) -> i64 { a * 2 }` | `fn f(a: int) -> int => a * 2` | the one-line form |
| `i64`, `f64`, `bool` | `int`, `float`, `bool` | no other widths |
| `String`, `&str` | `string`, `text` | `text` is for players to read, and may be translated |
| `Vec<T>`, `vec![1, 2]` | `[T]`, `[1, 2]` | |
| `HashMap<K, V>` | `[K: V]` | keeps the order keys were added in |
| `Option<T>`, `Some(x)`, `None` | `T?`, `x`, `none` | |
| `if let Some(x) = v` | `if let x = v` | |
| `v.unwrap_or(0)` | `v ?? 0` | |
| `v.map(\|b\| b.points)` | `v?.points` | |
| `Result<T, E>` | `-> T fails E` | [surprise 3](#3-failure-is-fails-and-a-failure-undoes) |
| `f()?` | `try f()` | |
| `enum Reward { Coins(u32), Nothing }` | `enum Reward { coins(count: int), nothing }` | cases are lowercase, and their values are named |
| `Reward::Nothing` | `.nothing` where the type is known, else `Reward.nothing` | |
| `match`, `_ =>` | `match`, `else =>` | every case covered, as in Rust |
| `#[non_exhaustive]` | every enum of another mod | a match on another mod's enum needs `else` |
| `trait Shape { fn area(&self) -> i64; }` | `value trait Shape { fn area() -> int }` | no `&self`: the value is implied |
| `impl Shape for Square { … }` | `struct Square: Shape { … }` | functions sit in the struct's body |
| `impl Square { … }` | functions in the struct's body, or `extend Square { … }` | |
| `fn f(s: impl Shape)` | `fn f(s: Shape)` | a copy for each struct type, as in Rust |
| `\|x\| x * 2` | `x => x * 2` | |
| `0..n` | `0 until n` | [surprise 4](#4-ranges-and-numbers-read-differently) |
| `for (k, v) in &m` | `for k, v in m` | |
| `async fn`, `.await` | a function that waits, called plainly | [surprise 5](#5-the-host-owns-the-runtime) |
| `tokio::spawn(f())`, `handle.abort()` | `start f()`, `task.cancel()` | |
| `println!("{x}")` | `print("{x}")` | every string literal puts values in with `{…}` |
| `pub`, `pub(crate)` | `pub`, `internal fn` | a plain `fn` is its unit's alone |
| `mod`, `use` | a mod's files share one namespace; `import` names another mod's items | |
| a guard's `Drop` | `defer { … }` | runs when its block ends, however it ends |

Traits, enums and `match` work as you expect:

```patina
value trait Shape {
    fn area() -> int
}

struct Square: Shape {
    side: int

    fn area() -> int => side * side
}

struct Rect: Shape {
    w: int
    h: int

    fn area() -> int => w * h
}

enum Fit { exact, spare(room: int), too_big }

actor Packer {
    var packed = 0

    fn fit(s: Shape, room: int) -> Fit {
        let left = room - s.area()
        if left == 0 {
            return .exact
        }
        if left < 0 {
            return .too_big
        }
        return .spare(room: left)
    }

    on start {
        for space in [9, 12] {
            match fit(Square(side: 3), room: space) {
                .exact => { packed += 1 }
                .spare(left) => print("{left} to spare")
                .too_big => print("no room")
            }
        }
        match fit(Rect(w: 2, h: 8), room: 12) {
            .too_big => print("the rect doesn't fit")
            else => { packed += 1 }
        }
    }
}
```

- A struct's function reads its fields by their bare names. The whole value is `self`.
- `value trait` is the kind of trait structs offer. A plain `trait` is a trait of
  things: units offer it, and a struct that offers one is an error (P0436).
- `fn fit(s: Shape, …)` is Rust's `impl Shape` in argument position. The compiler makes
  a copy of `fit` for each struct type it is called with, so `s.area()` goes straight
  to that struct's function. Patina has no type parameters: a trait parameter is how a
  function is generic.
- A case's values are matched by position, under names you choose (`.spare(left)`).
- A call's first argument is bare, and the rest are labelled (`room: space`).

## Five surprises

### 1. No borrows and no lifetimes

Patina has no references to values. Assigning a struct, a list or a map copies it, so
two names never share one, and nothing can be aliased. Lists and maps copy on their first
change after a copy, so the copy is cheap. There is no `&`, no `&mut` and no lifetime to
write. The one reference is a host's handle, such as Bevy's `Entity`. It names a thing in
the world by its id, and one kept in a var reads `none` once the thing is gone.

```patina
struct Pos { x: int, y: int }

actor Mover {
    on start {
        var a = Pos(x: 1, y: 2)
        let b = a
        a = Pos(x: a.x + 5, y: a.y)
        print("a.x is {a.x}, b.x is {b.x}")

        var xs = [1, 2, 3]
        let ys = xs
        xs.add(4)
        print("xs has {xs.count}, ys has {ys.count}")
    }
}
```

On the toy host it prints:

```text
a.x is 6, b.x is 1
xs has 4, ys has 3
```

A struct's field isn't a place of its own: `a.x += 5` is an error (P0310). You build
the new value and assign it whole, as the example does with `a`.

Who may change what is a rule of the language, not of borrows. A unit's vars change
only through its own code. A struct's functions compute only, so there is no
`&mut self`:

```patina fails=P0491
struct Counter {
    n: int

    fn bump() {
        n += 1
    }
}
```

The compiler reports ``P0491 `bump` only works things out: a struct's function changes
nothing.`` Make the new value where the state lives: `c = Counter(n: c.n + 1)` in the
unit that holds `c`.

### 2. Ownership is only for unique values

Rust moves every value that isn't `Copy`. Patina moves only a value its type marks as
**unique**: the toy writes `sole struct`, Manifold writes `unique struct`. A unique
value stands for something there is one of, such as a ticket or a key. It is handed
over, never copied, and using it after that is an error (P0721), as in Rust.

The rule is stricter than Rust's in one way. A Rust value may be dropped at the end of
its scope. A unique Patina value must be handed on or destroyed on purpose:

```patina
sole struct Ticket {
    seat: int
}

actor Gate {
    var admitted = 0

    fn admit(t: Ticket) {
        admitted += 1
        t.destroy()
    }

    on start {
        let t = Ticket(seat: 4)
        let seat = t.seat
        admit(t)
        print("admitted seat {seat}")
    }
}
```

Leave out `admit(t)` and the ticket would vanish:

```patina fails=P0706
sole struct Ticket {
    seat: int
}

actor Gate {
    on start {
        let t = Ticket(seat: 4)
        print("seat {t.seat}")
    }
}
```

The compiler reports ``P0706 `t` would vanish here: it's never given to anyone.``

- Reading a field copies the field, so `t.seat` is always fine.
- A unique value can't be held across a `wait` (P0724), since a wait ends the run.
- A **conserved amount**, such as a currency, is a unique number whose total is kept:
  it moves by `split` and `merge`, and only `mint` and `burn` change the total.

[Unique values](unique-values.md) covers both.

### 3. Failure is `fails`, and a failure undoes

Patina has no `Result` type. A function that can fail says so after its result, with an
enum of reasons: `-> int fails Refusal`. Every caller must handle it (P0703), with a
`match`, a fallback (`??`), `if let`, or `try`, which is Rust's `?` written in front.

Rust's `?` returns early and keeps what the function already changed. A Patina function
that fails leaves no trace, though its caller handles the failure:

```patina
enum Refusal { closed, too_poor }

actor Toll {
    let open = true
    let fee = 3
    var collected = 0

    fn charge(purse: int) -> int fails Refusal {
        if !open { fail .closed }
        if purse < fee { fail .too_poor }
        collected += fee
        return fee
    }

    fn charge_twice(purse: int) -> int fails Refusal {
        let first = try charge(purse)
        let second = try charge(purse - first)
        return first + second
    }

    on start {
        match charge_twice(5) {
            paid: int => print("paid {paid}")
            .closed => print("closed")
            .too_poor => print("too poor, collected {collected}")
        }
    }
}
```

On the toy host it prints `too poor, collected 0`. The first `charge` added 3 to
`collected`. The second failed, so `charge_twice` failed, and the 3 was undone with it.

- The success is a type arm in the `match` (`paid: int =>`).
- `try` passes the failure up unchanged, so the caller must fail with the same enum
  (P0709). There is no `From` conversion: to change the reason, `match` it.
- A handler can't fail: every failure is handled by the time it reaches one.
- A function that can fail can't wait (P0807), so no other code sees it half done.

A **fault** is Patina's panic: an overflow, a `div` by zero, a list written outside its
items. The whole run is undone, the host reports the line, and the game keeps running.
[Failure](failure.md) covers both.

### 4. Ranges and numbers read differently

`..` includes its end in Patina, as Kotlin's does. `0..n` counts `n` too. Write
`0 until n` for Rust's `0..n`. The compiler warns when a list's count ends a `..`:

```patina warns=P0922
actor Grid {
    var cells: [int] = [4, 5, 6]

    on start {
        for i in 0..cells.count {
            print("{i}")
        }
    }
}
```

The warning, ``P0922 `0..cells.count` counts `cells.count` too, one past the last item``,
comes with a fix that writes `0 until cells.count`.

- `/` divides exactly, so `7 / 2` is `3.5`. `div` is whole-number division. Writing
  `x = 7 / 2` into an `int` is P0304.
- `div` and `%` round down, toward minus infinity: `-1 div 16` is `-1` and `-1 % 16` is
  `15`. They match Rust's `div_euclid` and `rem_euclid` for a positive divisor, so grid
  maths works at negative coordinates.
- `int` overflow is a fault in every build. Rust wraps in a release build; Patina
  never does, so a replay or a prediction never differs between builds.
- Numbers carry units: `2s`, `20m`, `6m/s`, `90deg`. Adding a distance to a time is an
  error.
- A body in `{ }` ends with `return`. A tail expression there is an error (P0319), with
  a fix that adds the `return`. `if` and `match` used as values still give their last
  expression.

### 5. The host owns the runtime

A Rust program owns its `main`, its threads and its allocator. A Patina mod owns none of
them. You write units, and the **host** runs them: it calls their handlers, keeps their
state, steps time, and decides what a script may call. Code compiles to WebAssembly and
runs in the host's sandbox.

Concurrency is a `wait`. It pauses the code it stands in, and the rest of the game runs
on. Nothing else runs between two lines of a run, so there is no `Mutex`, no `Send` and
no `Sync`. There is no `async` either: calling a function that waits makes the caller
wait. `start` runs one alongside and gives a `Task`:

```patina
actor Beacon {
    var flashes = 0
    var job: Task? = none

    fn blink() {
        for n in 1..5 {
            wait 1s
            flashes += 1
            print("flash {n} at tick {clock.now()}")
        }
    }

    on start {
        job = start blink()
    }

    on tick {
        if clock.now() == 25 {
            job?.cancel()
            print("cancelled at tick 25")
        }
    }
}
```

On the toy host, which steps ten ticks a second, it prints:

```text
flash 1 at tick 10
flash 2 at tick 20
cancelled at tick 25
```

- The host's clock is the clock. A `wait` counts the host's time, and pausing the game
  pauses the wait.
- The host keeps a unit's vars and its paused calls. On a host that runs edits live, a
  saved script replaces the running code. Each var that keeps its name and type keeps
  its value.
- A loop that never ends is the host's to stop: a wasm host meters each run with fuel.

[Waits and tasks](waits-and-tasks.md) covers waits, and [Units and
state](units-and-state.md) covers what the host keeps.

## What Patina leaves out

| Rust | In Patina |
|---|---|
| references and lifetimes | none: values are copied |
| `unsafe`, raw pointers, FFI | none: a mod reaches the world through the host's calls |
| macros and derives | none. `print` and `{…}` are built in, and `==` on structs needs no derive |
| type parameters, `<T: Shape>` | a parameter of a value trait ([Traits](traits.md)) |
| integer widths, `u8` to `u128` | `int` and `float` |
| `loop`, `while let` | `while` and `for` |
| closures passed to your own functions, `Box<dyn Fn>` | a closure stays in a `let` or goes to a list function (`filter`, `map`, `sort_by`) (P0914) |
| `&mut self` methods | a unit's functions change its vars; a struct's compute only |
| `panic!`, `unwrap()` | `fail` with a reason, or `??` and `if let` on an optional; a mistake such as an overflow is a fault |
| a `mod` tree inside a crate | one namespace per mod ([Mods](mods.md)) |

## When to write a Rust mod instead

Whether you can write a mod in Rust is the host's choice. On the Bevy host your game is
already Rust: write systems in Rust, and use Patina for logic you change while the game
runs. Manifold lets a mod be written in either language. Its `cargo mod` writes a Rust
mod's **interface**, the text a Patina mod is built against. So the two call each other
with full checking ([Interfaces](../reference/interfaces.md)).

Reach for Rust when:

- you need a Rust crate, or an engine call that the host's Patina prelude doesn't
  offer;
- the code is a library other Rust code uses directly.

Reach for Patina when:

- you tune the code while you play: a save applies to the running game, where a Rust
  mod needs a cargo build and a reload;
- the code waits, or its state must survive your edits.

Speed is rarely the reason. Manifold's measurements put Patina's gameplay code at or
ahead of a Rust wasm mod, and its compute loops close to one
([performance goals](https://github.com/Manifold-Game/patina-manifold/blob/main/docs/performance-goals.md)).
For Manifold's side, see [docs.manifold.quest](https://docs.manifold.quest/).

## Where to go next

- [Getting started](getting-started.md): build the toolchain and run a script.
- [Traits](traits.md): value traits, traits of things, and generic functions.
- [Unique values](unique-values.md): the one place Patina keeps ownership.
- [Mods](mods.md): `pub`, `import`, and building against another mod.
- [Effective Patina](effective-patina.md): how experienced Patina code is written.

## In the reference

- [Types](../reference/types.md): numbers, quantities, optionals, lists, maps and
  conversions.
- [Items](../reference/items.md): structs, enums, traits, generic functions and `extend`.
- [Statements](../reference/statements.md): `match`, patterns, loops and `defer`.
- [Expressions](../reference/expressions.md): arithmetic, ranges, calls and closures.
- [Failure](../reference/failure.md): `fails`, `try` and what a failure undoes.
- [Unique values](../reference/unique.md): unique structs and conserved amounts.
- [Waits and tasks](../reference/waits-and-tasks.md): `wait`, `start` and `Task`.
- [Modules](../reference/modules.md): a mod's namespace, `pub` and `import`.
- [Interfaces](../reference/interfaces.md): the text a Rust mod's toolchain writes.
- [Error codes](../reference/errors/README.md): every error with an example and its fix.
