# Unique values

Some values stand for something there is exactly one of: a ticket, a key, a coin. Patina
can hold such a value to a rule: it is never copied, only handed over, and it never
vanishes. The compiler checks the rule in every body, so code can't forge a second
ticket or lose a coin by forgetting it.

## Unique structs

A host gives the rule a word, a modifier of class `affine`: the toy's `sole struct`,
Manifold's `unique struct`. A struct so marked is **unique**, and so is a struct that
holds one.

- **Handed over, never copied.** Giving a unique value to a function, storing it, or
  returning it hands it over. Using it after that is an error (P0721), and so is handing
  it over in a loop, where a second turn would hand it again (P0723).
- **Read freely.** Its fields can always be read: reading copies the field, not the
  value.
- **Never vanishing.** A unique value must be handed on or destroyed. Leaving one unspent
  is an error at the first line after its last use (P0706), with a quick fix that inserts
  the hand-over. A value handed over in only one branch "might be gone" after it (P0722).
- **Destroyed on purpose.** `key.destroy()` spends a unique struct's value.
- **Not held across a wait** (P0724): a wait ends the run, so the value must be put
  somewhere first. A closure can't hand one over (P0725).
- **Kept in a map.** A unique struct is kept in flight in a map
  (`var seats: [int: Ticket] = [:]`), taken out with `remove`; not in a plain `var`,
  since nothing would take it out of one. The generic backend can't keep a unique
  value between runs yet, so on a data-only host a unique value lives within a run, and
  a var that would keep one is refused (P0985).

```patina
sole struct Key {
    code: int
}

actor Vault {
    fn melt(k: Key) -> int {
        let worth = k.code * 2
        k.destroy()
        return worth
    }

    on start {
        let k = Key(code: 21)
        let seen = k.code            // reading a field copies the field
        let worth = melt(k)          // `k` is handed over here
        print("seen {seen}, melted for {worth}")
    }
}
```

The same key used twice is the mistake the rule catches:

```patina fails=P0721
sole struct Key {
    code: int
}

actor Vault {
    fn melt(k: Key) -> int {
        let worth = k.code
        k.destroy()
        return worth
    }

    on start {
        let k = Key(code: 21)
        let a = melt(k)
        let b = melt(k)
    }
}
```

A unique struct can't stand where a trait is wanted (P0729): a generic function would
copy it.

## Conserved amounts

A **conserved amount** is a unique value that is also a number whose total is kept: a
currency, a stock of something. A host declares the kind of declaration that makes one,
a kind of class `conserved` (Manifold's `amount Coins`), and each amount then has:

| | |
|---|---|
| `Coins.mint(n, reason: "…")` | makes `n`, the only way an amount comes from nothing; the reason is fixed text (P0467) |
| `c.burn("…")` | ends one, with a fixed reason |
| `c.split(n)` | takes `n` out of `c`, giving a new amount |
| `c.merge(other)` | hands `other` over into `c` |
| `c.value` | how much it holds, a whole number |
| `Coins.zero` | an empty amount, where a var holding one starts (P0701) |

Amounts are whole numbers (P0330), compare with plain numbers, and never do arithmetic:
`split` and `merge` move value, and the total is the same before and after. An amount is
unique, so every rule above holds for it too, and an amount can't be destroyed: it is
burned (P0727).

What a host keeps of an amount, and how a move is drafted and applied, is its own
backend's: the generic backend has no conserved kinds yet, so a data-only host refuses an
amount type where it is declared (P0983).
The toy declares none, so this page has no example of one; Manifold's reference has
them.
