# Changes to the language

> **Draft, for the owner to adopt or change.** Nothing on this page is a promise yet. It
> gathers what [decisions.md](../decisions.md) already guarantees (marked **decided**,
> with where) and proposes the rest (marked **proposed**), with the questions left at the
> end.

A creator who ships a mod built with Patina 1.0 should be able to trust four things: a
newer compiler still compiles their source, the mod they shipped still loads, the worlds
their players saved still open, and the calls paused in those worlds still carry on. This
page says what a newer compiler may change and what it keeps, for each of those, and how
long something old keeps working once it is on its way out.

## What a version number means

**Proposed.** The compiler's version is `major.minor.patch`:

- a **patch** fixes the compiler's own defects and changes nothing this page keeps;
- a **minor** version adds to the language: new syntax, new types and functions, new
  checks that give warnings, and rules that were marked provisional, confirmed;
- a **major** version may remove or change what this page keeps, after the deprecation
  below.

## Source

**Proposed.** A script that compiles with no error under 1.x compiles under every later
1.y, and means the same thing: the same values, the same order of work, the same events
raised. These may still change in a minor version:

- **New warnings.** A newer compiler may warn about code an older one accepted silently.
  A warning never stops a build.
- **New words.** A new word of the language is a word only where the grammar expects it,
  as `amount`, `data` and `brush` are today; the reserved words (the 23 listed in
  [Lexical structure](lexical.md#words-of-the-language)) stay the only words that can
  never be a name.
- **Names in a mod's scope.** A dependency or the host adding a name never changes code
  that worked: the mod's own names win (**decided**, dec:44-49, X1), and a mod's type
  may take a name the engine later gives one of its own (**decided**, dec:16-21).
- **A compiler defect.** Code that compiled only because the compiler failed to check a
  rule this reference states may stop compiling, with an error that says what changed and
  a quick fix where one exists. Each such change is listed in the release notes.
- **Provisional rules.** A rule marked (provisional) may change in a minor version until
  the owner confirms it. Patina 1.0 confirms or drops each one first, so that 1.0 itself
  has none (the 1.0 checklist's criterion 7).

**Decided:** matching on another mod's enum always needs `else`, so a `pub enum` gaining a
case is a compatible change (dec:247-250, O1).

## Error codes

**Proposed.** A code (`P0712`) names one mistake for as long as the language has it: it is
never reused for another, and a code the compiler stops giving stays reserved. A message's
words, its help and its quick fixes may improve in any version; tools and tests that need
to recognise a mistake use its code.

## Built mods

**Proposed.** A mod built by any 1.x compiler keeps loading, unchanged, on every engine
release that supports the host contract it was built against: a newer compiler never
requires a creator to rebuild. Rebuilding the same source with a newer compiler gives a
component that the engine reloads in place of the old one live, with no restart, unless
the engine's own contract changed.

Between mods, what must agree comes from source, not from a build's layout (**decided**,
dec:1546-1559): a trait's key and its functions' ids are hashes of their names, and a
mod built against another shape of a trait is never called with values it can't read.
Each release publishes its interface, and servers check dependents at load, refusing with
a clear message rather than failing mid-game (**decided**, dec:1483-1489, X6; grading a
release's changes as breaking, compatible or internal is not built yet).

## Saved worlds

Component state is saved by name and converted forward (**decided**, dec:1817-1830, O5):
an added var starts at its starting value, a removed one is dropped, a safe widening
converts, `was` renames, and `upgrade(old)` handles anything else. Each part's saved shape
is versioned per release in the mod's `.patina/shapes.txt` (**decided**, dec:1838-1853).

**Proposed.** A newer compiler building unchanged source gives every part the same shape
and the same persist version, so recompiling never resets or converts a saved value. A
change in how the compiler lays out a part's fields is a major change.

## Paused calls

**Decided** (dec:531-546): a wait's id is made from its function, what it says, its place
in its group and the group's size, and its layout names the locals it keeps by name and
type. Edits to other lines, a wait that says something else added elsewhere, and a newer
compiler keep every id and layout. A paused call whose wait changed finishes on the old
code (dec:527-530, M4), and a release that changes where a function waits cancels that
task and runs `on load`.

**Proposed.** A newer compiler never changes a wait's id or layout for unchanged source,
in any version, major ones included, since a paused call may outlive many releases of a
mod.

## Deprecation

**Decided** for a mod's own items: `deprecated("…")` keeps an old item working with a
warning until the mod's next major version (dec:1488-1489, X6; not built yet).

**Proposed** for the language:

1. A construct on its way out is first **deprecated**: it still compiles, with a warning
   that says what replaces it and a quick fix that rewrites it where the rewrite is
   mechanical (a `patina fmt` option would apply every such fix in a mod; not built).
2. It stays deprecated for at least **two minor versions and six months**, whichever is
   longer.
3. It is removed only in a **major** version. A mod built before the removal keeps
   loading; only rebuilding its source meets the error.

## Editions (an option)

**Proposed as an option, not a recommendation yet.** A mod could name the edition of the
language it is written in (`edition = "2027"` in `mod.toml`), as Rust does. A change that
would break source would then come as a new edition: mods on the old one keep compiling
unchanged under every newer compiler, and a mod moves when its creator chooses, with a
tool doing the mechanical part. This costs the compiler two readings of
the changed constructs for as long as the old edition is supported, and saves creators
from major versions entirely.

## What this page doesn't cover

- **Costs.** Fuel, memory and speed are measured and held by the compiler's tests, but a
  newer compiler may make a mod cheaper or, where a rule changes, dearer.
- **The host's surface.** The names in the host's prelude (`player.tell`,
  `world.set_block`) are the engine's; they change with the engine's contract versions,
  not the language's.
- **The formatter's output** may change in a minor version; `patina fmt` of formatted
  code is otherwise stable within a version.
- **The order of several diagnostics**, and which comes first when one mistake breaks two
  rules.

## For the owner to decide

1. Whether 1.x promises source compatibility as above, or editions carry it.
2. How long a deprecation lasts (two minor versions and six months, proposed).
3. Whether a compiler defect fixed in a minor version may break code that relied on it
   (proposed: yes, listed in the release notes, with a quick fix where one exists).
4. Whether a wait's id and layout are kept across major versions too (proposed: yes).
5. Whether the provisional rules are all confirmed or dropped before 1.0.
