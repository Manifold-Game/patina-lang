# What programming is, and getting ready

This first lesson gets your computer ready to make things with Patina. You'll learn what
a program is, open a window where you type commands, install two free tools, and build
the `patina` command. At the end you'll run a small example someone else wrote and watch
it remember a number between runs. You won't write code yet: that starts in the
next lesson.

## Programs, code and Patina

A **program** is a list of instructions a computer follows, one after another. Every
game you have played is a program. So is the web browser, and so is the clock on your
phone.

Instructions for a computer are written in a **programming language**: a set of words
and rules that both you and the computer can read. Instructions written in one are
called **code**.

**Patina** is a programming language for making games. You write small pieces of code
that say what happens in a game: a door that opens when you have enough keys, a slime
that bites back, a score that goes up. This track teaches you to write them, one idea at
a time.

## The terminal

Most of the time you use a computer by clicking. In this track you'll also type. A
**terminal** is a window where you type commands. A **command** is a line you type that
tells a program to do something. You press Enter, the program runs, and it writes its
answer in the same window.

Open one now:

- **Windows:** open the Start menu, type `Terminal`, and press Enter. (On older Windows,
  type `PowerShell` instead.)
- **macOS:** open Finder, then Applications, then Utilities, then Terminal.
- **Linux:** press Ctrl+Alt+T, or find Terminal in your applications menu.

You'll see a short line ending in a blinking cursor. That line is the **prompt**: the
terminal waiting for a command. Type this and press Enter:

```sh
cd ~
```

`cd` means "change folder", and `~` means your home folder, the one with your name on
it. Nothing much happens, and that is fine: some commands do their job quietly.

**Try it:** close the terminal and open a new one. You get a fresh prompt, already in your
home folder. You'll use that move often in this lesson, because a terminal only learns
about newly installed tools when it starts.

## Install Git and Rust

The `patina` command is the program that checks your Patina code and runs it. Today there
is no ready-made download for it. Instead, you **build** it: you fetch the code Patina
itself is written in, and turn that code into the `patina` program on your own computer.
A download is coming; until then, this takes two free tools:

- **Git** fetches the code from the internet.
- **Rust** turns it into a program you can run.

Follow the steps for your system, then close the terminal and open a new one.

**Windows**

1. Git: download the installer from https://git-scm.com/downloads/win, run it, and keep
   every default: click Next on each page, then Install.
2. Rust: download `rustup-init.exe` from https://rustup.rs and run it. If it says the
   Visual Studio C++ build tools are missing, choose "1) Quick install via the Visual
   Studio Community installer" and let that finish. It is a large download. Then choose
   "1) Proceed with standard installation". When it says Rust is installed, press Enter
   to close its window.
3. Close the terminal and open a new one.

**macOS**

In Terminal, run this. It installs Git and the tools Rust needs to finish a build:

```sh
xcode-select --install
```

A window opens and asks to install the tools. Click Install and wait for it to finish.
If the terminal says the tools are already installed instead, that's fine: go on.

Then install Rust. Press Enter when it asks which kind of install you want:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Close Terminal and open it again.

**Linux**

Install Git and the build tools with your system's own installer. It asks for your
password: type it and press Enter. Nothing appears on screen while you type it; that is
normal. If it asks whether to continue, type `y` and press Enter.

- Debian, Ubuntu, Mint: `sudo apt update`, then `sudo apt install git curl build-essential`
- Fedora: `sudo dnf install git curl gcc`
- Arch: `sudo pacman -S git curl base-devel`

Then install Rust with the same line as macOS, press Enter for the standard install,
and reopen the terminal:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

**Check, on every system.** Each of these prints one line with a version number:

```sh
git --version
cargo --version
```

`cargo` is Rust's helper for building programs. Patina needs Rust 1.85 or newer; a
fresh install is newer than that.

## Build the patina command

Now fetch Patina's code and build it. Type these one at a time:

```sh
git clone https://github.com/Manifold-Game/patina-lang
cd patina-lang
cargo install --path crates/patina-cli --locked
cargo install --path crates/patina-toy --locked
```

The first line copies Patina's code into a new folder called `patina-lang`. The second
moves you into it. The third builds the `patina` command and installs it where your
terminal can find it, whatever folder you are in. The fourth installs the small practice
game that `patina` runs your code on.

Each build prints many lines and takes a few minutes the first time. It is done when you
see a line that starts with `Installed package` and the prompt comes back.

Check that it worked:

```sh
patina --version
```

```text
patina 0.0.0 (the front-end at C:\Users\you\.cargo\bin\patina.exe)
toy (sibling, C:\Users\you\.cargo\bin\patina-toy.exe): host toy (contract 0.1.0, `toy:host@0.1.0`)
```

You don't need to understand those lines yet. They say the `patina` command is ready,
and that it found the small practice game, the toy. You'll learn more about it in the
next lesson.

Later, to get a newer Patina, go into the `patina-lang` folder, run `git pull`, and run
both install lines again with `--force` on the end.

## Run the counter

The `patina-lang` folder holds a few examples. One is a counter. Run it from inside
`patina-lang`, where your terminal still is after the build:

```sh
patina run hosts/toy/examples/counter Counter.total
```

```text
starting at 0
tick 1: count 1
tick 2: count 2
every other tick
tick 3: count 3
= 3
store Counter--version = 1
store Counter.count = 3
```

The practice game the patina command comes with is a small game with no pictures. It
runs your code and shows you what your code writes, line by line. Here it ran the
counter's code, which counted to 3.

The command reads like this: `patina run`, then the folder that holds the example. The
slashes in `hosts/toy/examples/counter` separate each folder from the one inside it.
`Counter.total` at the end asks the counter for its final count, which is the `= 3`
line. The two `store` lines are the practice game's note of what it kept for next time.
You'll learn to read those last lines later; for now, watch the first line.

Now run the same command again:

```sh
patina run hosts/toy/examples/counter Counter.total
```

```text
starting at 3
tick 1: count 4
tick 2: count 5
every other tick
tick 3: count 6
= 6
store Counter--version = 1
store Counter.count = 6
```

It started at 3. The practice game remembered the count from the last run and carried
on. Games do this all the time: your level, your coins and your high score are still
there tomorrow.

Here is the code that did it. It lives in the file
`hosts/toy/examples/counter/scripts/counter.pta`, which also starts with two lines of
notes for people, left out here:

```patina file=scripts/counter.pta
actor Counter {
    saved var count = 0
    var ticks_this_run = 0

    on start {
        print("starting at {count}")
    }

    on tick {
        count += 1
        ticks_this_run += 1
        print("tick {clock.now()}: count {count}")
    }

    on every 2t {
        console.print("every other tick")
    }

    fn total() -> int {
        return count
    }
}
```

Most of it won't make sense yet, and it doesn't need to. Look for the line
`print("starting at {count}")`. You can probably guess that it writes the first line of
the output. By lesson 12 you'll be able to read every line of this file.

**Try it:** run the command a third time. The first line should say `starting at 6`. Then
add `--fresh` to the end of the command, and the count starts over from 0.

## Make a home for your projects

You'll keep everything you make in this track in one folder, called `learn`, in your
home folder. Go home and make it:

```sh
cd ~
mkdir learn
```

`mkdir` means "make a folder". On Windows it prints a small table about the new folder;
on macOS and Linux it prints nothing. Your new folder is at `C:\Users\<you>\learn` on Windows,
`/Users/<you>/learn` on macOS, and `/home/<you>/learn` on Linux. Keep your projects
there, not inside `patina-lang`.

## If something goes wrong

- **`'git' is not recognized`, `command not found: cargo`, or similar.** The terminal
  was open before the install finished. Close it, open a new one, and try again. The same
  goes for `patina` after the build.
- **On Windows, an error that mentions `link.exe` or a linker.** The Visual Studio C++
  build tools step was skipped. Run `rustup-init.exe` again and choose the quick
  install.
- **On macOS, an error starting with `xcrun: error`.** Run `xcode-select --install`,
  let it finish, and try again.
- **`git clone` says the folder `patina-lang` already exists.** You fetched the code
  before, so it's already there. Go on from the next line, `cd patina-lang`.
- **`patina` isn't found, even in a new terminal, though the build said
  `Installed package`.** The command is in Cargo's own folder. Run it by its whole
  path instead: `~/.cargo/bin/patina --version`. That works on every system, and so
  does writing `~/.cargo/bin/patina` in place of `patina` in any command of this track.
- **`patina run` says no `patina-toy` is installed.** The fourth install line was
  skipped, or stopped early. Go into the `patina-lang` folder and run it again.
- **`patina run` says it can't find the counter.** It reads like this:

  ```text
  patina: hosts/toy/examples/counter: no such folder or file
  ```

  The terminal is in a different folder from `patina-lang`. Run `cd ~`, then
  `cd patina-lang`, and try again.

## What you learned

- A program is a list of instructions; code is instructions written in a programming
  language; Patina is a programming language for making games.
- A terminal is a window where you type commands. `cd` changes folder, `mkdir` makes one.
- Git fetches code and Rust builds it. You used them to build and install the `patina`
  command and the toy it runs your code on.
- `patina run` ran the counter example on the practice game, and the game remembered its count
  between runs.

Next: [Your first script](02-your-first-script.md)
