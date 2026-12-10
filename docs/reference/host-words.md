# A host's words

Patina's parser knows no host's words. A host adds them in its **profile**, the `surface`
section of its `host.json`, and its **prelude**, a `.pta` file of signatures. This page
says how those words appear in code, so a script on any host reads the same way. How a
host declares them is [Writing a host](../hosts.md).

Each word a host declares names one of the core's mechanisms, by its **class**. The word
is the host's; what it does is the core's. So `saved var` on the toy and `sync var` on
Manifold are written the same way, in the same place, and the checker reads each through
its host's profile.

| Where it stands | Shape | Toy | Manifold | Bevy |
|---|---|---|---|---|
| a declaration | `<kind> Name { … }` | `actor` | `component`, `block`, `item`, `brush`, `amount`, `data` | `script` |
| before a declaration, a member or a field | `<modifier> var` | `saved`, `sole` | `sync`, `client`, `predicted`, `unique`, `sum`, `any` | |
| a handler of no event | `on <form>` | `tick` | `tick` | `update` |
| a block statement | `<context> { … }` | | `server` | |
| between `on` and a name | `on <family> name(…)` | | `request` | |
| after a timer's interval | `, <option>: value` | | `chance` | |
| after a var's starting value | `<clause> .case` | | `merge` | |
| a number's unit | `4<unit>` | `t` | `t` | |
| a type the host builds in | `Name` | | `Entity`, `Player` | `Entity` |

A word the profile doesn't declare is an error where it is written, and so is a declared
word in a place its profile doesn't allow. A host's word is known by where it stands, so
elsewhere it is a name, unless the profile lists it as `reserved`: no name in its
scripts may be a reserved word (P0101). A host that gains a word breaks no script that
named something so.

```patina fails=P0101
widget Gadget {
    var n = 1
}
```

```patina fails=P0101
saved actor Keeper {
    var n = 1
}
```

## Kinds

A **kind** is a word that declares a unit. Its profile entry says:

- its **class**, what the core does with it: `attached` (state and behaviour, one copy
  for each carrier, or one on a host of singletons), `per_handle` and
  `per_handle_with_state` (behaviour for one host handle at a time), `tool`,
  `attachment_for`, `conserved` (an amount, [Unique values](unique.md#conserved-amounts))
  and `records` (a folder of data);
- its **shape**: `body` (`actor Counter { … }`), `for` (`gizmo for Hinge { … }`),
  `in_folder` (`data Chapter in "quests/"`) or `bare` (`amount Coins`);
- what its handlers **hear**: the host's events under a prefix, others by name, and the
  handler forms it takes;
- its **receivers**, names its code reads without declaring them: Bevy's `script` reads
  `entity`, the entity it is on; Manifold's `block` reads `block`;
- its **side**, when its code runs on another side than the authority's.

```patina
// The toy's one kind: an `attached` unit of `body` shape that hears `on tick`.
actor Counter {
    var count = 0

    on tick {
        count += 1
    }
}
```

## Modifiers

A **modifier** is a word written before a declaration, a `var`, an `event`, a handler,
a struct, a struct's field or an enum case's value. Its class says what it means:

| Class | Means | Toy | Manifold |
|---|---|---|---|
| `persist` | the host keeps the var outside the running module, so a new instance starts from the value the last one left | `saved var` | |
| `affine` | a struct that is never copied, only handed over | `sole struct` | `unique struct` |
| `replicate` | a var's value, or an event, reaches other machines; an argument may say which | | `sync var`, `sync(owner) var` |
| `side` | the declaration's code runs on another side | | `client component` |
| `rollback` | a handler that also runs ahead on the machine whose input raised it, undone where the authority disagrees | | `predicted on press` |
| `tick_sum` | equal raises of an event within a tick add this value up | | `sum amount: int` |
| `ref_way_out` | a list of records of which one is enough | | `any requires: [ref Quest]` |

```patina
sole struct Ticket {
    seat: int
}

actor Box {
    saved var sold = 0     // kept by the host's store between runs

    on start {
        let t = Ticket(seat: sold + 1)
        sold = t.seat
        t.destroy()
    }
}
```

## Handler forms

A **handler form** is `on <word>` with no event behind it, which the core runs itself.
Its class is `every_tick`: a timer of one of the host's ticks. The toy and Manifold call
it `on tick`; Bevy calls it `on update`, every frame. The core's own forms, `on start`
and `on every <interval>`, are every host's ([Events](events.md)).

## Sides and context blocks

A **side** is where code runs: the authority, where the world is decided; a local side,
each player's own machine; an editor. The toy and Bevy have one side each (`stage`,
`app`). A side may refuse effects its code can't make (a wait, an assignment, an
`emit`), each with the host's own code and message; a refusal is an error where the
effect is written.

A **context block**, `<word> { … }` as a statement, runs its code on another side
(Manifold's `server { … }` inside a predicted handler). A **trigger family** is a word
between `on` and a name, a named call another side makes (Manifold's
`on request sell(…)`); a **trigger option** is a labelled value after a timer's
interval (`on every 1s, chance: 0.05`); a **var clause** is a word after a var's
starting value (`merge .mean`). The toy declares none of these.

## Quantity units

A host may add **units** to the core's (`ms s min h d deg rad turn m cm`). The class
`ticks` is a count of the host's ticks, taken only where the host times something
itself: the toy's `on every 4t`.

## Handles and host types

A host's **handle** types are its references to things it owns, named in scripts as
`int` is: Bevy's and Manifold's `Entity`. The **carrier** is the handle a unit's code
runs for; a **narrowed** handle is a carrier of a narrower kind, which `match` and
`if let` find (Manifold's `Player`).

A host's other types are declared in its prelude, `host type Name: <repr>`. The
representation says how a value is carried: `unit` (one value, carried as nothing: the
toy's `Clock`), `handle`, or a **flat layout** the profile declares, such as Bevy's
`vec3`, three floats that add, subtract and compare axis by axis.

## The prelude

The prelude names what a script may call, in Patina:

```text
host type Clock: unit                            // a host type and its carriage
host let clock: Clock = "toy:clock"              // a global
host fn Clock.now() -> int = "Clock.now"         // a member, and its name in host.json
host let Entity.translation: Vec3 = "Transform.translation"   // a property (Bevy)
host event spawn() = "Script.spawn"              // an event a kind hears (Bevy)
```

A `host let` on a type is a property, read like a field (`entity.translation`); a
`host fn` is a member function (`clock.now()`); a bare `host let` is a global (`clock`).
The string after `=` is the member's key in `host.json`, which names the WIT function
behind it. Comments above a line are its documentation, which an editor shows. A script
reads the prelude's names as it reads its own, and a mod's own type may take a host
type's name: in the mod's code the name is the mod's.

```patina
actor Clockwatch {
    var last = 0

    on tick {
        last = clock.now()
        store.set("seen", value: last)
        let kept = store.get("seen") ?? 0
        print("tick {last}, kept {kept}")
    }
}
```

## Messages in the host's words

A core error that speaks of a host's thing uses the host's noun: on the toy, "this
actor"; on Manifold, "this component". A host fills these from its profile's `words`
table; a role it leaves out reads as the core's neutral noun ("unit", "entity",
"host"). An error the host's own rules raise has the host's own code and words.
