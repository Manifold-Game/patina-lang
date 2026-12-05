# Lexical structure

How a script's text is read: files, comments, names, words of the language, literals and
where a statement ends.

## Files

A script is a UTF-8 text file ending in `.pta`, under a mod's `scripts/` folder. A
byte-order mark at the start of a file is ignored. All of a mod's scripts make one
namespace: a name declared in one file is used bare in every other
([Mods and dependencies](mods.md)).

## Comments

`//` starts a comment that runs to the end of the line. There are no block comments.

```patina
// A counter on a sign.
component Counter {
    sync var clicks = 0   // shown on the sign

    on use(by: Player) {
        clicks += 1 // one more
    }
}
```

The comment lines directly above a declaration are its **documentation**: the editor's
hover shows them, and the first sentence of a trait function's documentation is the
reason its rule gives when broken ([Components and data](components-and-data.md#traits)).
A comment at the end of a setting's line is its **tooltip** in the inspector and in an
editor tool's options.

## Names

A name is a letter or `_`, then letters, digits and `_`, in ASCII. Case is part of the
rule, and the compiler enforces it:

| Capitalized (`KingOfTheHill`) | lowercase (`time_left`) |
|---|---|
| types, structs, enums, traits, amounts, components, blocks, items, brushes, data kinds | settings, vars, locals, parameters, functions, fields, enum cases, `needs` names, events |

A name that code reads bare (a local, a setting, a var, a function, a `needs` name, an
event, a type) can't be one of the language's words below. A parameter, a field and an
enum case may be any word, because they are written as a label (`for: 2s`) or after a
`.` (`.in`). A parameter whose label is a word of the language gives its body a second
name to read ([Items](items.md#functions)).

### Words of the language

These words are never a name:

```text
break  component  continue  defer  else  emit  event  fail  fn  for  if  in  let
match  needs  on  pub  return  sync  try  var  wait  while
```

These are words only where the grammar expects them, and names elsewhere: `acts`,
`amount`, `block`, `brush`, `client`, `data`, `div`, `down_to`, `enum`, `extend`,
`fails`, `first`, `gizmo`, `predicted`, `server`, `start`, `step`, `struct`, `trait`,
`until`, `upgrade`, `was`, `where`, `with`, and an event's name after `on`.

The built-in types (`int`, `float`, `bool`, `string`, `text`, `time`, `angle`,
`distance`, `speed`, `rate`, `Moment`, `TimeOfDay`, `Entity`, `Player`, `Task`) can't be
taken as a type's name. `true`, `false` and `none` are values; `self`, `entity`,
`block`, `holder`, `world`, `data`, `me` and the editor's `edit`, `draw` and `handle`
are names the language and the host give ([Expressions](expressions.md#names)).

## Literals

### Numbers

An `int` is digits, with `_` anywhere between them to group them: `3_600`. A `float`
has a `.` with a digit on each side: `0.5`, never `.5` or `5.`. There are no hexadecimal
literals, exponents or character literals. A minus sign is an operator, but a negative
literal works wherever a value does, the smallest `int` included.

### Quantities

A number glued to a unit is a **quantity**: its type is the unit's kind, and it is kept in
the kind's base unit.

| Kind | Units | Kept in |
|---|---|---|
| `time` | `ms`, `s`, `min`, `h`, `d`, `t` (ticks) | seconds |
| `angle` | `deg`, `rad`, `turn` | radians |
| `distance` | `m`, `cm` | metres |
| `speed` | a distance unit over a time unit: `18m/s`, `5m/min` | metres a second |
| `acceleration` | a speed over a time unit: `9.8m/s/s`, `60m/s/min` | metres a second, a second |
| `spin` | an angle unit over a time unit: `180deg/s`, `0.5turn/s` | radians a second |
| `rate` | a bare number over a time unit: `2/s`, `30/min`, `1/d` | times a second |

The unit is glued: `8min`, never `8 min`. `2 / s` divides by something named `s`, and
`2/min(a, b)` divides by a call. Ticks count only a block timer's interval
(`on every 20t`); a rate over ticks (`2/t`) and a tick anywhere else are refused (P0902). A bare `0` is a
quantity of any kind, so `time_left > 0` reads as you'd expect. There is no percent unit:
a fraction is a decimal (`0.05`), and `%` is the remainder.

```patina
component Turret {
    let reach = 20m
    let swing = 90deg
    let reload = 1.5s
    let fire_rate = 30/min
    let bolt_speed = 18m/s
    var heat = 0s

    on every 1 / fire_rate {
        heat += reload
        if heat > 0 {
            heat -= 1s
        }
    }
}
```

### Time of day

Two digits, `:`, two digits is a point on the clock face of the world's day, of type
`TimeOfDay`: `20:00`, `06:30` ([Types](types.md#time)).

### Text

A text literal is written in double quotes. Whether it is player-facing `text` or
internal `string` is decided by where it is used ([Types](types.md#text-and-strings)).

- `{expr}` inside it puts in a value: `"{winner.name} wins!"`. Text inside the braces is
  a literal of its own, with the same rules.
- The escapes are `\n`, `\t`, `\"`, `\\`, `\{`, `\}` and `\u{hex}`. Any other is an
  error at the escape.
- A literal ends on its line: a backslash never continues it, and one that never closes
  on its line is an error. There are no multi-line literals.
- A `}` with nothing to close is text.

```patina
component Greeter {
    let name = "traveller"
    var visits = 0

    on use(by: Player) {
        visits += 1
        by.tell("Welcome, {name}!\nVisit {visits}. Press \{use\} to start.")
    }
}
```

A setting's text is fixed: `{…}` in a setting's value isn't filled in. Which values
`{…}` takes is in [Types](types.md#text-and-strings).

### Assets

`@namespace:path` names an asset: a sound, an item kind, a block, an input action, a
screen, a prefab. The namespace is a mod's id (`base`, `game`); the path is names joined
by `/` or `.`. The compiler checks that the asset exists and is of the kind the place
wants ([Types](types.md#assets)).

```patina
component Bell {
    let chime = @base:door_creak

    on use(by: Player) {
        play_sound(chime)
    }
}
```

### Other values

`true` and `false` are the `bool`s. `none` is the missing value of any optional type. A
list is written `[1, 2, 3]` and a map `[1: "a", 2: "b"]`, with `[]` and `[:]` empty
([Types](types.md#lists)).

## Lines and statements

A newline ends a statement, and `;` separates statements written on one line
(`{ spread(); return }`). A line carries on to the next when:

- it ends inside an open `(` or `[`;
- it ends with an operator, `,`, `=`, `=>` or `->`;
- the next line starts with `&&`, `||` or `??`;
- the next line starts with `.` or `?.` (a chain of calls), unless that line has a `=>`
  outside brackets, which makes it a `match` arm (`.waiting => …`).

```patina
component Gate {
    let opens_at = 2
    var open = false
    var guests = 0

    on use(by: Player) {
        guests += 1
        let ready = guests >= opens_at
            && !open
        if ready { open = true; by.tell("The gate opens.") }
    }
}
```

## Nesting

Code nests at most 256 levels deep. A level is an expression, a block or an `else`
branch around a piece of code, so each operator of a long chain counts, and an
interpolation counts on from the text it is in. Deeper code is one error, where it goes
too deep.
