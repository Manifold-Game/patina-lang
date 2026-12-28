# Mods

This chapter shows how to split a game into mods and choose what other mods may use. You
will build on another mod's work, call across mods, and share traits. It also covers
releasing new versions without breaking the mods that depend on yours.

## A mod is a folder of scripts

A **mod** is Patina's unit of sharing: a folder of scripts that the compiler builds into
one WebAssembly component. The scripts live under `scripts/`. Everything else in the
folder (a manifest, data, assets) belongs to the host.

On the toy host, the manifest is `patina.toml`. It names the mod and its host:

```toml
[package]
name = "bank"
host = "toy"
```

```text
bank/
  patina.toml
  scripts/
    bank.pta
    audit.pta
```

The mod's **id** (`bank`) is how other mods and the host name it. Manifold's manifest
is `mod.toml` instead, and other hosts have their own ([Hosts](hosts.md)).

## One namespace across files

Every script in a mod shares one namespace. What one file declares, every other file
uses by its bare name, in any order. A mod's own files never import each other.

```patina mod=garden file=scripts/plants.pta
struct Plant {
    name: string
    height: int = 0
}

fn grown(p: Plant) -> Plant => Plant(name: p.name, height: p.height + 1)
```

```patina mod=garden file=scripts/bed.pta
actor Bed {
    var tallest = 0

    on start {
        let rose = grown(Plant(name: "rose"))
        tallest = rose.height
    }
}
```

- `bed.pta` uses `Plant` and `grown` with no `import` line.
- Each type and unit name is declared once in the whole mod (P0404). So is each
  top-level function (P0420).
- Moving a declaration to another file changes nothing for the code that uses it.

There is no `mod` tree inside a mod. Files are for you to organise; the mod is the
boundary that matters.

## Choosing what other mods see

Inside its own mod, `pub` changes little. It decides what other mods may use: the
mod's **surface**. Here is a small bank, the example for the rest of this chapter:

```patina mod=bank id=bank
pub enum Short { broke }

pub actor Bank {
    pub var cash = 10
    var audits = 0

    pub fn take(n: int) -> int fails Short {
        if n > cash {
            fail .broke
        }
        cash -= n
        print("the bank pays {n} and keeps {cash}")
        return cash
    }

    internal fn audit() {
        audits += 1
    }
}
```

| Declaration | In its own mod | In other mods |
|---|---|---|
| `pub struct`, `pub enum`, `pub trait`, `pub type` | used | named, built, matched, offered |
| `pub fn` on a `pub` unit | called | called |
| `pub var` on a `pub` unit | changed by any unit | read, never written (P0213) |
| `pub let` on a `pub` unit | read | read, never written |
| `pub event` on a `pub` unit | emitted and heard | heard |
| `internal fn` | called by every unit | not reachable (P0230) |
| anything else | its unit's or its mod's own | unknown |

Other mods read `cash` but can't write it. To change it they call `take`, so the bank
keeps its own rules. A mod that tries to write it is refused:

```patina deps=bank fails=P0213
actor Thief {
    needs vault: Bank

    on start {
        vault.cash = 0
    }
}
```

The compiler reads a `pub var` for other mods through a getter it makes. So the var's
layout stays the bank's own business.

A public signature is public all the way down. A `pub fn` can't take or return a type
that other mods can't see:

```patina fails=P0417
struct Receipt {
    amount: int
}

pub actor Till {
    pub fn last() -> Receipt => Receipt(amount: 0)
}
```

Mark `Receipt` as `pub` and the error goes away. Without that, a mod calling `last()`
couldn't say what it got back.

## Depending on another mod

A mod lists the mods it builds on. It is then built against their surfaces and nothing
else of them. Where the list lives is the host's:

- **Toy:** `patina.toml` has no dependency key. The toy runs several mods written in one
  script, each started by a line `// mod <id>`, with `uses` for its dependencies:
  `// mod shop uses bank`. A `?` marks one optional: `// mod shop uses bank?`.
- **Manifold:** the `[deps]` table of `mod.toml` ([docs.manifold.quest](https://docs.manifold.quest/)).

A shop that depends on the bank:

```patina mod=shop deps=bank
enum Shelf { empty }

actor Shop {
    needs vault: Bank
    var stock = 0

    fn sell(price: int) fails Shelf {
        let left = vault.take(price) ?? fail .empty
        print("the bank keeps {left} inside the sale")
        if stock < 1 {
            fail .empty
        }
        stock -= 1
    }

    on start {
        sell(4) ?? print("no sale")
        print("the bank keeps {vault.cash} after it")
    }

    fn cash() -> int => vault.cash
}
```

- `Bank` and `Short` are visible bare, as if the shop had declared them.
- The shop's own names win. Adding a dependency never changes code that already worked.
- `needs vault: Bank` reaches the bank's unit, as `needs` reaches one of the mod's own
  ([Units and state](units-and-state.md)).

A mod you don't depend on is unknown, even when the host has it loaded:

```patina fails=P0608
actor Teller {
    fn is_broke(s: bank.Short) -> bool => s == .broke
}
```

Two more rules handle names that clash:

- When two dependencies both declare a name, the bare name is an error where you use it
  (P0609). Say which one with its mod: `bank.Short`.
- `import bank.Short as Shortfall` at the top of a file names it `Shortfall` in that file
  only.

Code writes each `-` in a mod's id as `_`, since `-` is subtraction: the mod `base-logic`
is `base_logic` in code.

## Calling another mod

The shop's `vault.take(price)` is a call into another mod. To run the pair on the toy,
put both in one script. Write `// mod bank` before the bank and `// mod shop uses bank`
before the shop, then run:

```text
patina run <folder> shop::Shop.cash --ticks 0
```

```text
the bank pays 4 and keeps 6
the bank keeps 6 inside the sale
no sale
the bank keeps 10 after it
= 10
```

Read it line by line:

1. `take` runs as the bank, in a run of its own inside the shop's. It changes the
   bank's own `cash`.
2. Back in the shop, the call has returned: the bank keeps 6.
3. The shop's `sell` then fails, because its shelf is empty.
4. The bank's payment is undone with the rest of `sell`'s work. The bank keeps 10 again.

The rule behind line 4: **a call into another mod is part of the caller's run.** What
the callee changed lasts only as long as the caller's run does. A caller that fails
afterwards, or a run that faults, undoes the callee's changes too.

A call that fails undoes only itself. If `take` fails with `.broke`, the bank is left
as it was before the call. The shop handles `.broke` as it handles any failure, and its
own work stays ([Failure](failure.md)).

Patina works this way so that a failure never leaves half a change behind in another
mod. Each mod still keeps its own rules. The callee's code runs on its own state, and
on Manifold under its own mod's permissions.

> [!NOTE]
> A mod that is running can't be called back into. Say the bank, inside `take`, called
> back into the shop through a trait the shop offers. That call would trap. The run that
> started it all ends there, and its changes are undone.

## Hearing another mod's events

A `pub event` of a `pub` unit reaches the mods that depend on its mod. A dependent hears
it through a `needs`, as it hears one of its own units' events:

```patina mod=bells id=bells
pub actor Bell {
    pub event rang(times: int)

    pub fn ring(times: int) {
        emit rang(times: times)
        print("the bell rings {times} times")
    }
}
```

```patina mod=porch deps=bells
actor Porch {
    needs bell: Bell
    var heard = 0

    on start {
        bell.ring(2)
        print("the porch's call returns")
    }

    on bell.rang(times: int) {
        heard += times
        print("the porch hears {times} rings")
    }

    fn total() -> int => heard
}
```

Run as `// mod bells` and `// mod porch uses bells`, with the entry
`porch::Porch.total`:

```text
the bell rings 2 times
the porch's call returns
the porch hears 2 rings
= 2
```

- The porch's handler runs last. The host keeps another mod's events until the run that
  started it all ends. Then each handler runs in a run of its own ([Events](events.md)).
- An event raised in a run that is undone is dropped with it, so no mod hears it.
- A trait's event reaches further: a mod that hears it through the trait
  (`on Weighs.tipped(w, by: int)`) hears every offerer's, in any mod, depending only on
  the trait's mod ([Traits](traits.md#events-on-a-trait)).

## Optional dependencies

A mod can use another mod when it is there and go on without it when it isn't. Mark the
dependency optional (on the toy, `uses lamps?`), then ask for it with `if mod`:

```patina mod=lamps id=lamps
pub trait Lit {
    fn glow() -> int
}
```

```patina mod=app deps=lamps optional=lamps
actor App {
    fn light() -> int {
        if mod lamps {
            print("lamps are here")
            return 1
        } else {
            print("no lamps today")
            return 0
        }
    }
}
```

With `lamps` loaded, `app::App.light` prints `lamps are here` and gives 1. With the toy's
`// mod lamps unloaded`, it prints `no lamps today` and gives 0.

The host answers `if mod` at run time. An optional dependency's names exist only inside
its `if mod` block (P0621). That holds for a `needs` on one of its units too.

## Sharing traits across mods

A trait declared in one mod can be offered by units in any mod that depends on it. The
trait's mod then finds and calls them without knowing they exist:

```patina mod=lights id=lights
pub trait Glows {
    fn brightness() -> int
    fn label() -> string => "glowing at {brightness()}"
}

pub actor Lamp: Glows {
    fn brightness() -> int => 5
}

actor Panel {
    fn total() -> int {
        var sum = 0
        for g in world.all(Glows) {
            print(g.label())
            sum += g.brightness()
        }
        return sum
    }
}
```

```patina mod=candles id=candles deps=lights
actor Candle: Glows {
    fn brightness() -> int => 1
}
```

Run on the toy as `// mod lights` and `// mod candles uses lights`, with the entry
`lights::Panel.total`:

```text
glowing at 5
glowing at 1
= 6
```

- `world.all(Glows)` found the candle, though `lights` doesn't depend on `candles`.
- A call through the trait goes to the mod that offers it: `brightness()` ran in
  `candles` and gave 1.
- `Candle` left out `label`, so it got the trait's default. A default runs in the mod
  that declares the trait, with the offerer as its receiver.

Two mods agree on a trait by its key (`lights::Glows`) and its shape: its functions and
events as written, hashed. A mod built against another shape of the trait is never found,
so it is never handed bytes it can't read. A `value trait` works the same way for structs: a function in one
mod takes any struct that offers it, a dependent mod's too ([Traits](traits.md)).

### Offering a trait for another mod's unit

`lights` declares a trait and `candles` has a unit that never heard of it. A third mod
that depends on both can join them with `extend`:

```patina mod=glue_lights id=lights
pub trait Glows {
    fn brightness() -> int
}

actor Panel {
    fn total() -> int {
        var sum = 0
        for g in world.all(Glows) {
            sum += g.brightness()
        }
        return sum
    }
}
```

```patina mod=glue_candles id=candles
pub actor Candle {
    pub var wax = 3
}
```

```patina mod=wicks id=wicks deps=glue_lights,glue_candles
extend candles.Candle: Glows {
    fn brightness() -> int => 10
}
```

- `world.all(Glows)` now finds the candle, and `brightness()` runs in `wicks`.
- Inside, `self` is the candle. The mod uses only what `candles` makes `pub`.
- A unit offers a trait once. If two mods offer `Glows` for `Candle`, the host refuses
  the one it loads second and names both, even when they write different functions of
  the trait.

## Interfaces: what a dependent reads

A dependent never sees a mod's code. It reads the mod's **interface**: the `pub`
declarations, written as Patina text with no bodies. The compiler writes it from your
`pub` items, and a dependent's build checks every use against it.

An interface for the bank looks like this:

```text
patina-interface 4 producer=patina/0.4.0 edition=2026 ns=bank
pub enum Short { broke }

pub actor Bank {
    pub var cash = 10
    pub fn take(n: int) -> int fails Short
    // internal fn audit
}
```

- The private `audits` var and every function body are left out.
- `audit` appears only as a comment, so a dependent that calls it learns why it can't
  (P0230).

`patina interface check` reads a file like this one as a dependent's build would:

```text
$ patina interface check bank.pta
bank.pta: the interface of `bank` reads clean
```

The format is open. Another toolchain, such as a Rust mod's `cargo mod` on Manifold,
writes the same text for the mods it builds. A Patina mod calls those mods with the
same checking it gets for Patina mods ([Interfaces](../reference/interfaces.md)).

## Versions: what a bump means

A release's interface is what it promises. Each release is graded against the last
one's interface:

| Grade | What changed | After `1.2.0` | After `0.4.1` |
|---|---|---|---|
| **breaking** | a `pub` item, a function's signature, an enum's case, a struct's field or a trait's function is gone or changed; a `pub fn` became `internal`; a struct field or trait function was added with no default | `2.0.0`, a new major | `0.5.0`, a new minor |
| **compatible** | only additions: an item, a function, an event, an enum case, a field or trait function with a default; or something newly `deprecated` | `1.3.0`, a new minor | `0.4.2`, a new patch |
| **internal** | the interface is the same | any higher version | any higher version |

Below 1.0 each grade moves down one place, as Cargo reads versions. A publish that
understates the grade is refused. The toy host has no publishing command, so this book
can't show a grade on it. Manifold's `patina publish` grades each release
([docs.manifold.quest](https://docs.manifold.quest/)).

Adding an enum case is compatible because of a rule dependents follow. A `match` on
another mod's enum needs `else`, even when it names every case there is today:

```patina deps=bank fails=P0715
actor Clerk {
    fn why(s: Short) -> string {
        return match s {
            .broke => "the bank is broke"
        }
    }
}
```

With `else => "something else"` as a last arm, the clerk keeps building when the bank
adds `.closed`.

To take something away, mark it first: `deprecated("use take")` before a declaration
keeps it working. Each dependent that uses it gets a warning (P0449) with your words.
Remove it at your next major version.

## In the reference

- [Modules](../reference/modules.md): one namespace, the public surface, dependencies,
  imports and versions
- [Interfaces](../reference/interfaces.md): the interface format, its marks, and what
  another toolchain may write
- [Items: traits](../reference/items.md#traits): defaults, events, and traits of things
  and of values
- [Signatures](../reference/signatures.md) and [the value
  encoding](../reference/value-encoding.md): how two mods agree on a call
- [Writing a host: calls on a data-only host](../hosts.md#calls-on-a-data-only-host):
  how a host routes and undoes calls between mods
- [Events: handlers](../reference/events.md#handlers): hearing a needed unit's events,
  another mod's among them
- [Error codes](../reference/errors/README.md): P0213, P0230, P0404, P0417, P0449,
  P0608, P0609, P0621 and P0715, each with an example and its fix
