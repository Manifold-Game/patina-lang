# Your first script

In this lesson you write your own Patina code for the first time. You'll make a small
project that says hello, run it, and then make it do something on every step of the
game's clock. Along the way you'll learn how a project is laid out, what an actor and a
handler are, and how to read the notes `patina` gives you when something is wrong.

## A project is a folder

A **project** is a folder that holds one thing you're making. It has two parts:

- a file called `patina.toml`, which gives the project its name and says which game runs
  it;
- a folder called `scripts`, which holds your code.

A **script** is a file of Patina code. Its name ends in `.pta`.

Make the folders for your first project. Open a terminal; it starts in your home folder,
where you made `learn` in the last lesson. On Windows:

```powershell
mkdir learn/hello/scripts
```

On macOS or Linux:

```sh
mkdir -p learn/hello/scripts
```

That makes `hello` inside `learn`, and `scripts` inside `hello`. (On Windows it prints a
small table about the new folders, as it did in the last lesson.) You can also make
folders by clicking, in File Explorer or Finder.

You'll write your code in a text editor: a program for writing plain text, with no fonts
or pictures. We recommend Visual Studio Code: it is free on
Windows, macOS and Linux. Open it, choose File, then Open Folder, and pick your `learn`
folder. Your project folders appear down the left side. To make a file, right-click a
folder there and choose New File, then type the file's name.

VS Code can also help you as you type: it underlines mistakes before you run anything,
and tidies your code when you save. That takes Patina's extension, which the
[editor setup](../book/editor-setup.md) page shows how to install. It is optional:
everything in these lessons works without it.

Make a new file in `learn/hello` called `patina.toml`, and type these three lines:

```toml
[package]
name = "hello"
host = "toy"
```

The first line is a heading; leave it as it is. The second gives the project its name,
the same as its folder. The third says which game runs it: the practice game the
`patina` command comes with. That game is small and has no pictures. It runs your code
and shows what your code writes. From now on we'll call it **the toy**.

## Write the script

Make a second file, `learn/hello/scripts/hello.pta`, and type this:

```patina file=scripts/hello.pta
actor Hello {
    on start {
        print("Hello, world")
    }
}
```

Every word matters, so here it is a piece at a time.

`actor Hello` makes an **actor**: a thing in the game with its own code and its own
memory. This one is called `Hello`. An actor's name starts with a capital letter.

The curly brackets `{` and `}` mark a **block**. What is inside a block belongs to what
comes before it. Everything between the first `{` and the last `}` belongs to `Hello`.

`on start` is a **handler**: a block the game runs when something happens. `on start`
runs once, when the game begins. Its block holds what to do then.

`print("Hello, world")` writes one line of output. The words in double quotes are what
it writes. The quotes tell Patina where the words begin and end; they aren't printed.

Each line inside a block is pushed in four spaces further than the line that opens the
block. That push is called **indentation**. Patina doesn't need it to understand your code, but you do: it
lets you see at a glance what belongs to what.

## Check it and run it

Save the file. In the terminal, ask `patina` to check your project:

```sh
patina check learn/hello
```

```text
hello: 1 script checked
```

`check` reads every script and reports any problems. None here. Now run it:

```sh
patina run learn/hello
```

```text
Hello, world
```

That line came from your code. You wrote a program, and the computer followed it.

**Try it:** add a second line under the `print` line, `print("I am a Patina script.")`,
with the same indentation. Save, and run again. You'll see:

```text
Hello, world
I am a Patina script.
```

The lines run one after another, top to bottom, in the order you wrote them.

## Reading an error

Everyone types something wrong sometimes. When you do, `patina` tells you what and
where. Change `print` to `prnt` and run the check again:

```patina file=scripts/hello.pta fails=P0208
actor Hello {
    on start {
        prnt("Hello, world")
    }
}
```

```text
scripts/hello.pta:3:9 P0208 there is no function `prnt`
  help: did you mean `print`?
  fix: change it to `print`
```

That is an **error**: a note that something in a script is wrong. Read it in parts:

- **Where:** `scripts/hello.pta:3:9` is the file, then line 3, then column 9, which
  means the ninth character along that line. Count along line 3 and you land on the
  `p` of `prnt`.
- **The code:** `P0208`. Every kind of error has its own code. The
  [error catalogue](../reference/errors/README.md) explains each one, with an example.
- **The message:** "there is no function `prnt`". Patina knows `print`, but not `prnt`.
  (You'll meet the word "function" properly in lesson 8.)
- **The help:** the `help:` line is Patina's guess at what you meant. `prnt` is one
  letter away from `print`, so it asks "did you mean `print`?".
- **The fix:** the `fix:` line says exactly what change would make it right. Some
  editors can make that change for you with one click.

A script never runs while it has an error. `patina run` prints the same error and runs
nothing. Put `print` back, and everything works again.

Help can also explain a rule. Make the actor's name start with a small letter,
`actor hello`, and check:

```patina file=scripts/hello.pta fails=P0401
actor hello {
    on start {
        print("Hello, world")
    }
}
```

```text
scripts/hello.pta:1:7 P0401 actor names are Capitalized: `hello`
  help: start it with a capital letter: only values, fields and functions start with a small one
  fix: rename it `Hello`
```

The `help:` line explains the rule: an actor's name starts with a capital letter. (You'll
meet values, fields and functions in the lessons ahead.) The `fix:` line says what to
change: rename it `Hello`.

Errors aren't a sign you are doing badly. They are `patina` catching a mistake before it
can cause trouble in a game. Here are three more you'll likely meet:

- Leave off the closing quote, `print("Hello, world)`, and you get
  `` P0101 this string never ends: add the closing `"` ``.
- Leave off the last `}`, and you get `` P0101 expected `}`, found the end of the file ``.
  It points at the very end of the file, because that's where Patina noticed. Every `{`
  needs its own `}`.
- If `patina` says `` patina: learn/hello: no scripts under `scripts/` ``, your script isn't
  in the `scripts` folder, or it was saved as `hello.pta.txt`. Some editors, such as
  Windows Notepad, add `.txt` on their own. Rename it to end in `.pta`.
- If `patina` says it can't find `patina.toml`, as in
  `` patina: learn/hello/patina.toml: no such folder or file ``, either the terminal
  isn't in your home folder, or the folder or file has a different name. Run `cd ~` and
  try again, and check that the file is called `patina.toml`, inside `learn/hello`.

## The game's clock: on tick

Games move in small steps, many times a second. The toy has a clock, and each step of
it is called a **tick**. A second handler, `on tick`, runs on every tick.

Add it to your actor, after the `on start` block and inside `Hello`'s last `}`:

```patina file=scripts/hello.pta
actor Hello {
    on start {
        print("Hello, world")
        print("I am a Patina script.")
    }

    on tick {
        print("The clock ticks.")
    }
}
```

Run it:

```sh
patina run learn/hello
```

```text
Hello, world
I am a Patina script.
The clock ticks.
The clock ticks.
The clock ticks.
```

`on start` ran once. Then the clock ticked three times, and `on tick` ran on each one.
`patina run` does three ticks unless you ask for a different number with `--ticks`:

```sh
patina run learn/hello --ticks 5
```

```text
Hello, world
I am a Patina script.
The clock ticks.
The clock ticks.
The clock ticks.
The clock ticks.
The clock ticks.
```

**Try it:** run with `--ticks 0`. You'll see only the two hello lines: `on start` always
runs, and with no ticks, `on tick` never does.

## Notes for people: comments

Two slashes, `//`, start a **comment**: a note for people reading the code. Patina skips
everything from `//` to the end of the line.

```patina file=scripts/hello.pta
// My first script: it says hello, then speaks on every tick.
actor Hello {
    on start {
        print("Hello, world")
        print("I am a Patina script.")
    }

    on tick {
        print("The clock ticks.")   // runs on every tick
    }
}
```

The output is the same as before. Comments are for you, and for anyone you share your
code with: they say why the code is the way it is.

**Try it:** put `//` at the start of the `print` line inside `on tick`. Run it, and the
tick lines are gone. Turning a line into a comment is a handy way to switch it off for
a moment without deleting it.

## A tidy-up tool

If your spaces and indentation get messy, `patina` can tidy them for you. `fmt` is short
for "format", which here means "lay out neatly". **Try it:** delete the spaces at the start
of a few lines in `hello.pta`, save, and run:

```sh
patina fmt learn/hello
```

```text
patina fmt: 1 of 1 reformatted
```

Look at the file again: every line is back in its place, four spaces per block. `fmt`
changes only the spacing, never what your code does. When nothing needs tidying, it says
`patina fmt: 0 of 1 reformatted` and leaves the file alone.

## What you learned

- A project is a folder with a `patina.toml` and a `scripts` folder; a script is a
  `.pta` file of code. The game that runs these projects is the toy.
- An actor is a thing in the game with its own code. A block is the part between `{`
  and `}`, and indentation shows what is inside what.
- A handler runs when something happens: `on start` once at the beginning, `on tick` on
  every tick of the game's clock.
- `print` writes one line. `//` starts a comment.
- `patina check` finds errors; `patina run` runs the project, three ticks unless
  `--ticks` says otherwise.
- An error tells you where (file, line, column), gives a code and a message, and often a
  `help:` and a `fix:`.

Next: [Boxes that remember: vars and lets](03-vars-and-lets.md)
