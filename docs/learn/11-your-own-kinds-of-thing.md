# Your own kinds of thing: structs and enums

So far every value has been one of Patina's own kinds: a number, some words, a yes or
no, a list. Games are full of things that are more than one value. A pet has a name
and a hunger level. A pet's mood is one of a few choices. In this lesson you run an
animal shelter. You make your own kind of thing, a pet, and your own set of choices,
its mood, and you use `match` to do something different for each choice.

## A kind of thing: struct

A **struct** is your own kind of thing, made of named parts. Each named part is called
a **field**. A pet has two fields: its name and how hungry it is.

Make the project folder `learn/shelter` with a `scripts` folder inside, and its
`patina.toml`:

```toml
[package]
name = "shelter"
host = "toy"
```

Then save this as `learn/shelter/scripts/shelter.pta`:

```patina file=scripts/shelter.pta
struct Pet {
    name: string
    hunger: int = 0
}

actor Shelter {
    on start {
        let biscuit = Pet(name: "Biscuit")
        let pip = Pet(name: "Pip", hunger: 7)
        print("{biscuit.name} has hunger {biscuit.hunger}.")
        print("{pip.name} has hunger {pip.hunger}.")
    }
}
```

```sh
patina run learn/shelter
```

```text
Biscuit has hunger 0.
Pip has hunger 7.
```

Here is what each part does:

- `struct Pet { … }` makes the new kind. It goes at the top of the file, outside the
  actor. Its name starts with a capital letter, like an actor's, because it is a type.
- `name: string` is a field: a name, a colon, and the field's type.
- `hunger: int = 0` is a field with a default value, like the parameters in lesson 8.
  If you don't give a hunger, the pet gets 0.
- `Pet(name: "Biscuit")` builds a pet. It looks like a function call, and every value
  has a label: the field it goes in. Biscuit's hunger is left out, so it is 0.
- `pip.name` reads one field, with the dot you met in lesson 5.

A struct gives a group of values one name. Instead of keeping `pip_name` and
`pip_hunger` side by side and hoping they stay together, you keep one `pip`.

**Try it:** add a third pet, `let rex = Pet(name: "Rex", hunger: 3)`, and a line that
prints his name and hunger. You see `Rex has hunger 3.`

### A common mistake: a value without its field

Every value you build a struct from needs its label, even the first one:

```patina file=scripts/shelter.pta fails=P0430
struct Pet {
    name: string
    hunger: int = 0
}

actor Shelter {
    on start {
        let rex = Pet("Rex")
        print("{rex.name}")
    }
}
```

```text
scripts/shelter.pta:8:23 P0430 each value of a `Pet` says which field it is
  help: write `field: value`; the fields are `name`, `hunger`
```

The help line lists the fields, so you can pick the right label: `Pet(name: "Rex")`.
Two more you may meet: leaving out a field that has no default gives P0433, and
naming a field the struct doesn't have gives P0431, often with a "did you mean" help.

## Keeping pets, and changing them

A shelter needs to keep its pets between ticks, so they go in a member. A list is the
natural place: `var pets: [Pet] = []` is a list of pets that starts empty.

Why not a member `var pet = Pet(name: "Rex")`? A member var's starting value must be
a plain value written out, like `0`, `""` or `[]`. A pet is built by a call, so
Patina refuses it with P0409, and its help says what to do: start it as `none`,
`var pet: Pet? = none`, and build the pet in `on start`. So you keep structs in a list,
or in a maybe that starts empty: `var star: Pet? = none`.

There is one more rule. You can't change one field of a struct on its own. A struct
is changed whole: you build a new one with the new values, and put it where the old
one was. When you take a pet out of a list, you get a copy, so changing the copy
couldn't reach the list anyway.

Here is the shelter with a list, a pet of the week, and an `on tick` that makes every
pet a little hungrier:

```patina file=scripts/shelter.pta
struct Pet {
    name: string
    hunger: int = 0
}

actor Shelter {
    var pets: [Pet] = []
    var star: Pet? = none

    on start {
        pets.add(Pet(name: "Biscuit"))
        pets.add(Pet(name: "Pip", hunger: 7))
        print("Pet of the week: {star?.name ?? "nobody yet"}")
        star = Pet(name: "Rex")
        print("Pet of the week: {star?.name ?? "nobody yet"}")
    }

    on tick {
        for i in 0 until pets.count {
            let p = pets[i] ?? continue
            pets[i] = Pet(name: p.name, hunger: p.hunger + 1)
        }
        for pet in pets {
            print("Tick {clock.now()}: {pet.name} has hunger {pet.hunger}.")
        }
    }
}
```

```sh
patina run learn/shelter --ticks 2
```

```text
Pet of the week: nobody yet
Pet of the week: Rex
Tick 1: Biscuit has hunger 1.
Tick 1: Pip has hunger 8.
Tick 2: Biscuit has hunger 2.
Tick 2: Pip has hunger 9.
```

The first loop in `on tick` goes through every place in the list. It takes the pet
there (`?? continue` from the last lesson skips a place with no pet), builds a new
pet with the same name and one more hunger, and puts it back in the same place.

`star?.name` is the `?.` from the last lesson: the star's name if there is a star.
A slot can hold a string in quotes of its own, so `?? "nobody yet"` works inside it.

### A common mistake: changing one field

This is the first thing most people try:

```patina file=scripts/shelter.pta fails=P0310
struct Pet {
    name: string
    hunger: int = 0
}

actor Shelter {
    var pets: [Pet] = []

    on tick {
        for pet in pets {
            pet.hunger += 1
        }
    }
}
```

```text
scripts/shelter.pta:11:13 P0310 `pet.hunger` can't be changed on its own: a struct is changed whole
  help: `pet` is a copy of an item of `pets`: loop over the places instead, `for i in 0 until pets.count`, and put a new `Pet` in each, `pets[i] = Pet(name: pet.name, hunger: pet.hunger + 1)`
```

The help is what the shelter's own `on tick` does: go through the places, and put a new
pet in each, with one more hunger. (There, the pet at each place is `p`, from
`let p = pets[i] ?? continue`.)

## One choice from a set: enum

A pet's mood is one of a few choices: happy, hungry or asleep. An **enum** is a kind
of value that is always one choice from a fixed set. Each choice is called a
**case**.

```patina file=scripts/shelter.pta
enum Mood { happy, hungry, asleep }

actor Shelter {
    var mood = Mood.happy

    on start {
        print("The shelter feels {mood}.")
        mood = .asleep
        print("Now it feels {mood}.")
    }
}
```

```text
The shelter feels Happy.
Now it feels Asleep.
```

The enum's name starts with a capital; its cases start with a small letter. A case is
written with a dot in front. Where Patina already knows the kind, `.asleep` is
enough: `mood` is a `Mood`, so `mood = .asleep` can only mean `Mood.asleep`. Where it
doesn't know yet, as in a starting value, write the enum's name too: `Mood.happy`.

When a case is printed, it starts with a capital letter, and a `_` becomes a space:
a case named `very_hungry` prints as `Very hungry`.

Why not use a string like `"happy"`? A typo like `"hapy"` would be a fine string, and
your game would quietly do the wrong thing. A typo in a case, `.hapy`, is an error
before the game runs.

### A common mistake: a case with no enum

```patina file=scripts/shelter.pta fails=P0209
enum Mood { happy, hungry, asleep }

actor Shelter {
    var mood = .happy

    on start {
        print("{mood}")
    }
}
```

```text
scripts/shelter.pta:4:17 P0209 `.happy` doesn't say which enum it comes from
  help: name the enum in a starting value, `Mood.happy`; after that, `mood = .hungry` is enough
  fix: Write Mood.happy
```

## match: one arm per case

Now the shelter can look after its pets. **match** looks at an enum value and picks
what to do for its case. Each line inside it is an **arm**: a case, then `=>`, then
what to do. This is the finished shelter:

```patina file=scripts/shelter.pta
struct Pet {
    name: string
    hunger: int = 0

    fn wants_food() -> bool => hunger > 5
}

enum Mood { happy, hungry, asleep }

actor Shelter {
    var pets: [Pet] = []

    fn mood_of(pet: Pet) -> Mood {
        if pet.wants_food() {
            return .hungry
        } else if pet.hunger == 0 {
            return .asleep
        }
        return .happy
    }

    on start {
        pets.add(Pet(name: "Biscuit"))
        pets.add(Pet(name: "Pip", hunger: 7))
        for pet in pets {
            match mood_of(pet) {
                .happy => print("{pet.name} wags and plays.")
                .hungry => print("{pet.name} paws at the food bowl.")
                .asleep => print("{pet.name} is curled up asleep.")
            }
        }
    }

    on tick {
        for i in 0 until pets.count {
            let p = pets[i] ?? continue
            pets[i] = Pet(name: p.name, hunger: p.hunger + 1)
        }
        for pet in pets {
            let face = match mood_of(pet) {
                .happy => "smiling"
                .hungry => "grumbling"
                .asleep => "snoring"
            }
            print("Tick {clock.now()}: {pet.name} is {face}.")
        }
    }
}
```

```sh
patina run learn/shelter --ticks 2
```

```text
Biscuit is curled up asleep.
Pip paws at the food bowl.
Tick 1: Biscuit is smiling.
Tick 1: Pip is grumbling.
Tick 2: Biscuit is smiling.
Tick 2: Pip is grumbling.
```

Three new things are in this script:

- **The match in `on start`** runs one arm for each pet: the arm whose case is the
  pet's mood.
- **The match in `on tick` gives a value.** Each arm gives words instead of doing
  something, and `face` gets the words of the arm that fits. This is how you choose
  words for a case when the capitalised case name doesn't read well in a sentence.
- **`fn wants_food() -> bool => hunger > 5`** is a function inside the struct. Every
  pet has it, and it reads that pet's own fields by their bare names. You call it with
  the dot: `pet.wants_food()`.

`mood_of` writes `return .hungry` without `Mood.`, because the function gives back a
`Mood`, so Patina already knows the kind.

**Try it:** run with `--ticks 6`. Biscuit's hunger climbs one each tick, and on tick 6
it reaches 6. You see `Tick 6: Biscuit is grumbling.`

### A common mistake: a case left out

A match must cover every case, so that no mood is forgotten. Leave out `.asleep`:

```patina file=scripts/shelter.pta fails=P0712
enum Mood { happy, hungry, asleep }

actor Shelter {
    var mood = Mood.happy

    on start {
        match mood {
            .happy => print("wags")
            .hungry => print("paws at the bowl")
        }
    }
}
```

```text
scripts/shelter.pta:7:9 P0712 this match doesn't cover `.asleep`
  help: every match covers every case; `else => {}` says the rest do nothing
  fix: Add an arm for `.asleep`
```

You can add an arm for `.asleep`, or an `else` arm, which catches every case the
other arms don't name: `else => print("rests")`. An `else => {}` arm does nothing for
the rest. Covering every case pays off later: add a fourth mood to the enum, and
Patina points at every match that needs to know about it.

Enum cases can also carry values of their own, such as a rain that is heavy or light.
The book covers that in [Structs and enums](../book/structs-and-enums.md), when you
are ready.

## What you learned

- A **struct** is your own kind of thing, made of named **fields**. Write it outside
  the actor; build it with every value labelled: `Pet(name: "Pip", hunger: 7)`.
- A field can have a default value: `hunger: int = 0`.
- Read a field with the dot: `pip.name`.
- A struct is changed whole: build a new one and put it in the old one's place.
- Keep structs in a list (`var pets: [Pet] = []`) or in a maybe (`var star: Pet? = none`).
- An **enum** is one choice from a fixed set of **cases**. Write `Mood.happy` where
  the kind isn't known yet, and `.happy` where it is.
- **match** runs the arm for a value's case, covers every case, and can give a value.
- A struct can have functions of its own, called with the dot: `pet.wants_food()`.

Next: [Slime Hunt: putting it together](12-slime-hunt.md)
