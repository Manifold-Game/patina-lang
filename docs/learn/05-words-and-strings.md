# Words: strings

So far your scripts have mostly worked with numbers. Games are full of words too: names,
titles, signs and messages. In this lesson you build a greeter for the village gate. It
says hello, counts the letters in a name, shouts it, makes a nameplate, and greets a new
visitor. You learn how Patina keeps words, how to ask them questions, and how to build
new lines of words from old ones.

## Words in a box

Words in double quotes are a **string**. You have been writing strings since lesson 2:
`"Hello, world"` is one. A string is a value like any other, so a var or a let can hold
one, and its type is `string`.

Make a project folder `learn/greeter` with a `scripts` folder and a `patina.toml`:

```toml
[package]
name = "greeter"
host = "toy"
```

Save this as `learn/greeter/scripts/greeter.pta`:

```patina file=scripts/greeter.pta
actor Greeter {
    var name = "Ada"
    let title = "Captain"

    on start {
        print("Hello, {title} {name}")
        print("A {title} earns {3 * 4} coins a day.")
    }
}
```

```sh
patina run learn/greeter
```

```text
Hello, Captain Ada
A Captain earns 12 coins a day.
```

The first line puts two strings into slots. The second is a reminder from lesson 4: a
slot can hold a whole sum, not only a name. Patina works out `3 * 4` and puts `12` in
its place.

**Try it:** change `"Ada"` to your own name and run it again. The first line greets you.

## Asking a string about itself: the dot

A string knows things about itself. You ask with a **dot**: the value, a `.`, then the
part you want. `name.length` asks `name` how many letters it has. Read the dot as
"'s": "name's length".

Here are the parts a string has:

- `length`: how many letters (spaces count too).
- `uppercased`: the same words in capitals.
- `lowercased`: the same words in small letters.
- `trimmed`: the same words without spaces at the start and end.
- `first(2)`: the first 2 letters. `last(2)`: the last 2.

`first` and `last` have brackets, like the calls in lesson 4, because you tell them how
many letters you want. The others need nothing from you, so they have none.

Replace the script with this:

```patina file=scripts/greeter.pta
actor Greeter {
    var name = "Ada"
    let title = "Captain"

    on start {
        print("Hello, {title} {name}")
        print("{name} has {name.length} letters")
        print(name.uppercased)
        print("{name.lowercased}")
        print("{name.first(2)} {name.last(2)}")
        let typed = "   Pip "
        print("Hello, {typed}.")
        print("Hello, {typed.trimmed}.")
    }
}
```

```text
Hello, Captain Ada
Ada has 3 letters
ADA
ada
Ad da
Hello,    Pip .
Hello, Pip.
```

`print(name.uppercased)` has no quotes, because `name.uppercased` is already a string:
it hands `"ADA"` straight to `print`. The `typed` lines show why `trimmed` is useful:
words typed by people often come with stray spaces, and `trimmed` tidies them away.

The parts without brackets are read, not called. Writing `name.length()` is a common
slip:

```patina file=scripts/greeter.pta fails=P0224
actor Greeter {
    var name = "Ada"

    on start {
        print("{name.length()}")
    }
}
```

```text
scripts/greeter.pta:5:22 P0224 `length` is read, not called
  help: write `key.length`, without `()`
```

The help line's example uses another name, `key`, but the advice is the same: drop the
`()` and write `name.length`.

**Try it:** add `print("{name.length * 2}")` at the end of `on start`. A slot can hold
a sum that uses the dot, so the last line is `6`.

## Building new strings

A string can be built from other strings with slots, and kept in a let. A nameplate
for the gate is `let plate = "{title} {name.uppercased}"`: with the name Ada, `plate`
is the string `"Captain ADA"`. You might expect `+` to join two strings, but
it doesn't:

```patina file=scripts/greeter.pta fails=P0311
actor Greeter {
    var name = "Ada"

    on start {
        print("Hello, " + name)
    }
}
```

```text
scripts/greeter.pta:5:27 P0311 `+` doesn't work on a string and a string
  scripts/greeter.pta:5:25: the operator
  help: `+` adds numbers; to put words and values together, write one string with a slot: `"Hello, {name}"`
  fix: write one string with a slot
```

The help line shows the way to do it: one string with a slot,
`print("Hello, {name}")`. One way of doing it means every line of words in a script
reads the same way.

A string var can change, like a number var: `name = "Grace"` puts a new name in the box,
and every line after it greets Grace. A let built from `name` earlier doesn't change with
it. It keeps the words it was made with. You'll see both in the whole greeter in the next
section.

## Special characters

A string starts and ends with `"`. So how do you put a `"` inside one? Write it as
`\"`. The `\` (a backslash) tells Patina the next character means something special:
here, a quote that is part of the words, not the end of them. There are four of these you'll need:

- `\"` is a double quote.
- `\n` starts a new line.
- `\{` and `\}` are curly brackets, so Patina doesn't read them as a slot.

Without the backslash, Patina thinks the string has ended:

```patina file=scripts/greeter.pta fails=P0101
actor Greeter {
    on start {
        print("She says "hi"")
    }
}
```

```text
scripts/greeter.pta:3:25 P0101 this `"` ends the string, so `hi` is outside it
  help: to put a `"` inside a string, write `\"`: `"She says \"hi\""`
  fix: escape the quotes inside the string
```

The string ended at the second `"`, so to Patina `hi` is a stray word outside it. The
help line shows the string with a backslash before each quote inside it.

Here is the whole greeter, with a new visitor and some special characters:

```patina file=scripts/greeter.pta
actor Greeter {
    var name = "Ada"
    let title = "Captain"

    on start {
        print("Hello, {title} {name}")
        print("{name} has {name.length} letters")
        print(name.uppercased)
        print("{name.lowercased}")
        print("{name.first(2)} {name.last(2)}")
        let typed = "   Pip "
        print("Hello, {typed.trimmed}.")
        let plate = "{title} {name.uppercased}"
        print(plate)
        name = "Grace"
        print("Now meet {title} {name}, who has {name.length} letters.")
        print(plate)
        print("She says \"hi\".\nThen she waves.")
        print("Slots look like this: \{name\}")
    }
}
```

```text
Hello, Captain Ada
Ada has 3 letters
ADA
ada
Ad da
Hello, Pip.
Captain ADA
Now meet Captain Grace, who has 5 letters.
Captain ADA
She says "hi".
Then she waves.
Slots look like this: {name}
```

**Try it:** at the end of `on start`, add a line that prints the name in capitals
inside quote marks. You need `\"` on each side of a slot:
`print("\"{name.uppercased}\"")`. The last line it prints is `"GRACE"`.

## What print takes

`print` takes exactly one string. To print several things on one line, put them all in
one string with slots. Giving it two values doesn't work:

```patina file=scripts/greeter.pta fails=P0221
actor Greeter {
    var name = "Ada"

    on start {
        print(name, "is here")
    }
}
```

```text
scripts/greeter.pta:5:9 P0221 `print` takes one string to write: `print("{count} left")`
```

The message shows the shape `print` wants, with `count` as a made-up name. For this
script that is `print("{name} is here")`.

And it has to be a string. A number on its own isn't one:

```patina file=scripts/greeter.pta fails=P0301
actor Greeter {
    var visitors = 3

    on start {
        print(visitors)
    }
}
```

```text
scripts/greeter.pta:5:15 P0301 what `print` writes must be a string, but this is an int
  help: put it in a string's slot: `print("{visitors}")`
  fix: put it in a slot
```

Put the number in a slot, as the help says: `print("{visitors}")`, or better,
`print("{visitors} visitors today")`.

## What you learned

- A **string** is words in double quotes. A var or a let can hold one.
- A slot can hold a whole sum: `{3 * 4}`, `{name.length * 2}`.
- The **dot** asks a value for one of its parts: `length`, `uppercased`, `lowercased`,
  `trimmed`, and `first(n)` and `last(n)` with brackets.
- `+` doesn't join strings. Build new strings with slots: `"{title} {name}"`.
- `\"`, `\n`, `\{` and `\}` put special characters into a string.
- `print` takes exactly one string.

Next: [Making decisions](06-making-decisions.md)
