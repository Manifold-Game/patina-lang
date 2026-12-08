# Lexical structure

How a script's text is read: files, comments, names, the words of the language, literals
and where a statement ends.

## Files

A script is a UTF-8 text file ending in `.pta`, under a mod's `scripts/` folder. A
byte-order mark at the start of a file is ignored. All of a mod's scripts make one
namespace: a name declared in one file is used bare in every other
([Modules](modules.md)).

## Comments

`//` starts a comment that runs to the end of the line. There are no block comments.

```patina
// A counter the host keeps.
actor Counter {
    saved var clicks = 0   // kept between runs

    on tick {
        clicks += 1 // one more
    }
}
```

The comment lines directly above a declaration are its **documentation**: an editor's
hover shows them. A comment at the end of a setting's line is its **tooltip**, where a
host shows settings to be tuned.

## Names

A name is a letter or `_`, then letters, digits and `_`, in ASCII. Case is part of the
rule, and the compiler enforces it:

| Capitalized (`KingOfTheHill`) | lowercase (`time_left`) |
|---|---|
| types, structs, enums, traits, a host's units (`actor Counter`) | settings, vars, locals, parameters, functions, fields, enum cases, events |

A name that code reads bare (a local, a setting, a var, a function, an event, a type)
can't be one of the language's keywords below. A parameter, a field and an enum case may
be any word, because they are written as a label (`for: 2s`) or after a `.` (`.in`). A
parameter whose label is a keyword gives its body a second name to read
([Items](items.md#functions)).

### Words of the language

The core owns three lists of words, and no host may declare a word on any of them.

These **keywords** are never a name:

```text
break  continue  defer  else  emit  event  fail  fn  for  if  in  let
match  needs  on  pub  return  try  var  wait  while
```

These are words only where the grammar expects them, and names elsewhere:

```text
acts  as  at_most  deprecated  div  down_to  enum  every  extend  fails  false  first
host  import  internal  look  mod  none  ref  self  set  start  step  struct  trait
true  type  until  upgrade  was  when  where  with
```

So `start f()` starts a task, and `let start = 1` is a local named `start`.

These are **future words**, which the core may take later: `const`, `dyn`, `impl`,
`macro`, `static` and `yield`. Each is a legal name in scripts until the core takes it,
and the core takes a new keyword only in a new edition, so old code keeps compiling.

A host adds words of its own: the kinds of declaration (`actor`), modifiers (`saved`),
handler forms (`tick`). Each is known by where it stands, so it is a name anywhere else
(`let tick = 1`), unless the host reserves it: the toy reserves `actor` and `saved`, so a
script on the toy can't name a local `actor` or `saved` (P0101), and a script on another
host can. See [A host's words](host-words.md).

The built-in types (`int`, `float`, `bool`, `string`, `text`, `time`, `angle`,
`distance`, `speed`, `acceleration`, `spin`, `rate`, `Task`) can't be taken as a type's
name. A host's types can: inside the mod the mod's type wins. `true`, `false` and `none` are values, and `self` is the
value a struct's function is called on.

## Literals

### Numbers

An `int` is digits, with `_` anywhere between them to group them: `3_600`. A `float`
has a `.` with a digit on each side: `0.5`, never `.5` or `5.`. There are no hexadecimal
literals, exponents or character literals. A minus sign is an operator, but a negative
literal works wherever a value does, the smallest `int` included.

### Quantities

A number glued to a unit is a **quantity**: its type is the unit's kind, and it is kept
in the kind's base unit.

| Kind | Units | Kept in |
|---|---|---|
| `time` | `ms`, `s`, `min`, `h`, `d` | seconds |
| `angle` | `deg`, `rad`, `turn` | radians |
| `distance` | `m`, `cm` | metres |
| `speed` | a distance unit over a time unit: `18m/s`, `5m/min` | metres a second |
| `acceleration` | a speed over a time unit: `9.8m/s/s` | metres a second, a second |
| `spin` | an angle unit over a time unit: `180deg/s`, `0.5turn/s` | radians a second |
| `rate` | a bare number over a time unit: `2/s`, `30/min`, `1/d` | times a second |

The unit is glued: `8min`, never `8 min`. `2 / s` divides by something named `s`, and
`2/min(a, b)` divides by a call. A bare `0` is a quantity of any kind, so
`time_left > 0` reads as you'd expect. There is no percent unit: a fraction is a decimal
(`0.05`), and `%` is the remainder.

A host may add units: the toy's `t` counts its ticks (`on every 4t`), and is taken only
where the host times something itself, a timer's interval. A tick anywhere else is
refused (P0902), since how long a tick lasts is the host's.

```patina
actor Turret {
    let reach = 20m
    let swing = 90deg
    let reload = 1.5s
    let fire_rate = 30/min
    let bolt_speed = 18m/s
    var heat = 0s

    on every 2s {
        heat += reload
        if heat > 0 {
            heat -= 1s
        }
    }
}
```

### Text

A text literal is written in double quotes. Whether it is `text`, words a host may
translate for its readers, or `string`, internal words, is decided by where it is used
([Types](types.md#strings-and-text)).

- `{expr}` inside it puts in a value: `"{name} wins!"`. Text inside the braces is a
  literal of its own, with the same rules.
- The escapes are `\n`, `\t`, `\"`, `\\`, `\{`, `\}` and `\u{hex}`. Any other is an
  error at the escape.
- A literal ends on its line: a backslash never continues it, and one that never closes
  on its line is an error. There are no multi-line literals.
- A `}` with nothing to close is text.

```patina
actor Greeter {
    let name = "traveller"
    var visits = 0

    on start {
        visits += 1
        print("Welcome, {name}!\nVisit {visits}. Write \{braces\} to show them.")
    }
}
```

A setting's text is fixed: `{…}` in a setting's value isn't filled in.

### Assets

`@namespace:path` names one of the host's assets: a sound, a kind of thing, an input.
The namespace is a mod's id; the path is names joined by `/` or `.`. The compiler checks
that the asset exists and is of the kind the place wants, from the host's catalogue and
the mod's own. The toy host has no assets.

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
actor Gate {
    let opens_at = 2
    var open = false
    var guests = 0

    on tick {
        guests += 1
        let ready = guests >= opens_at
            && !open
        if ready { open = true; print("The gate opens.") }
    }
}
```

## Nesting

Code nests at most 256 levels deep. A level is an expression, a block or an `else`
branch around a piece of code, so each operator of a long chain counts, and an
interpolation counts on from the text it is in. Deeper code is one error, where it goes
too deep (P0102).
