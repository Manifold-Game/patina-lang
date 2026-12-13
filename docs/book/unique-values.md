# Unique values

This chapter shows how to declare values that can't be copied, such as a ticket or a key.
It also covers amounts whose total is kept, such as a currency. You will hand them
between functions and storage, and read the errors the compiler gives when code would
copy or lose one.

## Why some values can't be copied

Most values in Patina are copied freely. `let b = a` gives you a second number, and both
are fine to use. That is wrong for things a game has exactly one of. A duplicated sword
is a dupe bug. Coins that appear from nowhere inflate an economy, and coins that vanish
on a crash anger players.

Patina lets you mark such a type **unique**. A unique value follows three rules, and the
compiler checks them in every function:

- It is never copied, only handed over.
- It never vanishes. Code hands it on or destroys it on purpose.
- Its fields can always be read.

So the code that could forge a second ticket or drop a coin doesn't compile. The host
then keeps what the code can't: a run that fails puts every unique value back where it
was.

## Declaring a unique struct

Each host gives the rule its own word. On the toy host it is `sole`:

```patina
sole struct Ticket {
    seat: int
}

actor Booth {
    fn admit(t: Ticket) {
        print("seat {t.seat} admitted")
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

- `Ticket(seat: 4)` makes a new ticket, as for any struct.
- `t.seat` reads a field. Reading copies the field's number, not the ticket.
- `admit(t)` hands the ticket over. `admit` now holds it, and must hand it on or destroy
  it.
- `t.destroy()` ends a unique struct on purpose.

| Host | Word |
|---|---|
| Toy | `sole struct Ticket { … }` |
| Manifold | `unique struct Ticket { … }` |

A struct that holds a unique value is unique too, whatever word it is declared with.
Other hosts may have unique types of their own: in Manifold an `ItemStack` is one. See
[Hosts](hosts.md).

## Handing a value over

Giving a unique value to a function, storing it, or returning it hands it over. After
that, the code that gave it can't use it:

```patina fails=P0721
sole struct Ticket {
    seat: int
}

actor Booth {
    fn admit(t: Ticket) {
        t.destroy()
    }

    on start {
        let t = Ticket(seat: 4)
        admit(t)
        print("admitted seat {t.seat}")
    }
}
```

The fix reads what you need first: `let seat = t.seat` before `admit(t)`, as in
[declaring a unique struct](#declaring-a-unique-struct). When that `let` is already
there, the compiler offers a quick fix that uses it.

The same rule covers branches and loops:

- A value handed over in only one branch of an `if` or `match` "might be gone" after it
  (P0722). Hand it on once on each path.
- A value handed over inside a loop would be handed over again on the next turn (P0723).
  Find the place in the loop, and hand it over after the loop.
- A unique struct can't stand where a trait is wanted (P0729). A generic function
  might copy it.
- A closure can't hand a unique value over (P0725). A list function may call a closure
  any number of times.

## Every value goes somewhere

A unique value can't be left unspent. If no line hands it on, the compiler reports it
where it would vanish:

```patina fails=P0706
sole struct Ticket {
    seat: int
}

actor Booth {
    on start {
        let t = Ticket(seat: 4)
        print("printed seat {t.seat}")
    }
}
```

The toy reports:

```text
scripts/main.pta:8:9 P0706 `t` would vanish here: it's never given to anyone.
  help: Give it with a call that takes it, put it in a map, or return it.
```

The error points where the value would vanish: the first line after its last use. Here
the `print` is both its last use and the last line, so the error points there. Add
`t.destroy()` after the `print` when the ticket should end.

A parameter of a unique type always takes the value it is given. The function's body
must hand it on, on every path. Patina never guesses this from the body. If it did, an
edit to one function's body could change what code in another mod compiled against.

## Keeping unique values in a map

A unit keeps unique values in a map, one per entry. `remove` takes one out to hand on:

```patina
sole struct Ticket {
    seat: int
}

actor Booth {
    var sold: [int: Ticket] = [:]
    var admitted = 0

    fn sell(seat: int) {
        if sold.contains(seat) {
            print("seat {seat} is taken")
            return
        }
        sold[seat] = Ticket(seat: seat)
    }

    fn scan(seat: int) {
        let t = sold.remove(seat) ?? return
        print("seat {t.seat} admitted")
        admitted += 1
        t.destroy()
    }

    on start {
        sell(4)
        sell(9)
        sell(9)
        scan(4)
        scan(4)
        print("{sold.count} ticket still out")
    }
}
```

```text
seat 9 is taken
seat 4 admitted
1 ticket still out
```

- `sold[seat]` gives a look at the entry, to read. A look can't be handed over (P0720);
  the compiler offers a quick fix that writes `remove`.
- `sold.remove(seat)` gives an optional. The second scan finds no ticket and returns.
- If the run fails after `remove`, the ticket goes back into the map.
- `sell` checks the seat first, because `sold[seat] = …` on a seat already sold faults.

Writing into an entry that already holds a unique value would lose the old one, so the
run faults at that line and is undone, on every host. For a unique struct the fault says
"`sold[seat]` already holds a ticket: putting another there would lose it"; for an
amount, "putting more there would lose them". Check with `contains`, or `remove` the old
value first.

A plain `var` can't hold a unique struct, since nothing could take the value out of it
(P0407). Use a map. On the toy, the host keeps a map's unique values between runs in its
ledger. A host with no ledger keeps unique values only within one run, and refuses a var
that would keep one (P0985).

## Unique values and waits

A `wait` ends the current run, and the code after it runs in a later one. A run must
hand on everything unique it holds before it ends. So code can't hold a unique value
across a wait:

```patina fails=P0724
sole struct Ticket {
    seat: int
}

actor Booth {
    fn admit_later(t: Ticket) {
        wait 1s
        t.destroy()
    }
}
```

Hand the value on before the wait, put it in a map, or wait before you take it. The
[Waits and tasks](waits-and-tasks.md#where-a-wait-can-stand) chapter lists the other
places that can't wait.

## Conserved amounts

A **conserved amount** is a unique value that is also a whole number whose total is
kept, such as a currency. The toy declares one with `stock`:

```patina
stock Coins

actor Shop {
    var wallet: Coins = Coins.zero
    var till: Coins = Coins.zero

    fn buy(price: int) {
        if let pay = wallet.split(price) {
            till.merge(pay)
            print("paid {price}")
        } else {
            print("can't afford {price}")
        }
    }

    on start {
        wallet.merge(Coins.mint(10, reason: "starting gold"))
        buy(6)
        buy(6)
        print("wallet {wallet.value}, till {till.value}")
    }
}
```

```text
paid 6
can't afford 6
wallet 4, till 6
ledger Shop.till = 6
ledger Shop.wallet = 4
```

The last two lines are the toy's ledger, where it keeps every amount. The coins moved,
and the total is still the ten that were minted.

| Operation | What it does |
|---|---|
| `Coins.mint(n, reason: "…")` | Makes `n` coins. It is the only way coins come from nothing. |
| `c.burn("…")` | Ends an amount, with a reason. |
| `c.split(n)` | Takes `n` out of `c`, as a new amount. |
| `c.merge(other)` | Hands `other` over into `c`. |
| `c.value` | How much `c` holds, as an `int`. |
| `Coins.zero` | An empty amount: the starting value of a var that holds one. |

- Amounts never do arithmetic. `split` and `merge` move value, and the total is the same
  before and after. They compare with plain numbers: `wallet > 5`.
- `split` of a var can fail, when the var holds less. Handle it with `if let`, `??` or
  `try`; the toy's error is `StockError.not_enough`.
- `split` of a value the run holds can't fail. Asking for more than it holds faults the
  whole run at that line, with both numbers: "`pay` holds 8 coins and can't give 9."
- An amount is never destroyed. It is burned (P0727), so the ledger records why it
  ended. A struct that holds an amount can't be destroyed either: burn the amount first.

In Manifold the word is `amount Coins`, and a var's `split` fails with `AmountError`,
which also has `.busy`. See the [Manifold docs](https://docs.manifold.quest/).

## How the host keeps moves safe

The compiler checks the code. The host keeps the values while the game runs. On the toy
and other hosts built on the generic backend:

- Each var or map entry that keeps an amount is a cell in the host's ledger.
- Each run is a transaction. A run that fails puts back every amount it took, as it
  puts back its vars.
- A function that fails undoes its own moves, even when its caller handles the failure.
- A run that would end still holding an amount is undone, and fails. The amount is not
  lost.

> [!NOTE]
> A host with no ledger refuses an amount type where it is declared (P0983). Unique
> structs still work there, within a single run.

## In the reference

- [Unique values](../reference/unique.md): the rules for unique structs and conserved
  amounts
- [Types](../reference/types.md): structs, maps and optionals
- [Failure](../reference/failure.md): how a failed run is undone
- [Error codes](../reference/errors/p07b.md): P0720 to P0729 cover unique values;
  P0706 is in [P0700–P0719](../reference/errors/p07a.md)
- [Writing a host](../hosts.md#conserved-amounts-the-ledger): how a host keeps the
  ledger
