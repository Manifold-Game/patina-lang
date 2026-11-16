# Slice 10: the auction house

The tenth rung of the ladder: `examples/scripts/05-auction-house`, one script. A player
lists a stack from their bag at a price; another buys it with coins from their purse;
the house keeps a fee and burns it; the seller is paid by mail; a listing whose time is
up goes back to its seller by mail.

**What is true at the end, in short.**

- **The example checks, compiles, links and runs end to end** as written, beside two
  stand-ins: rung 3's coin purse and a mail that delivers within its world (open
  question 6). Folder 05 passes every rung of the ladder, and the ladder rises on all
  four (19 / 15 / 24 / 14).
- **`a1`, `a2` and `a3` are said word for word**, message, help and fix, by a new flow
  pass over unique values (section 2).
- **Maps** are built: a component's `var` of `[int: V]`, stored as the engine's list of
  `{ key, value }` rows in the order added (Q2), read and changed in place in the run,
  with a loop reading the map it began with.
- **Requests** are built: declared, heard as the engine's `Request` event, their values
  decoded and checked by the module in either form, the sender first.
- **Item stacks** are the engine's held values: taken from a slot, kept in a map
  entry's own cell, given, and checked by the compiler to be in one place at a time.
  With the engine checking a run's item ops at the call (E2), `give` fails `BagFull`
  and keeps the stack, and the 257th cell is refused at the line in words.
- **Saves** that would lose items or coins are refused (Q10); a var that holds them may
  be renamed, since its cells now follow it (E9).
- **End to end**, every test the spec lists passes against `14f4618ae2`: twelve in
  `e2e/manifold/tests/auction.rs` (sell, a tampered sell, buy, each failed purchase,
  two buyers on one tick, expiry to a seller here, away and with a full bag, an
  offline seller paid after a restart, a restart, a live edit, nothing made or lost,
  a place that doesn't fit after its check, and the house under load) and one probe
  in `probes_server.rs`. They and the whole run found four defects of this compiler,
  all fixed here (section 4); the whole run is clean at the final head.
- **Under load** (section 7): a sell, a buy or the minute's timer costs about 800 fuel
  a listing in the house, most of it reading the whole map at each run (the spec
  expected about 80); 256 listings expiring at once 19 million. That is after three
  changes made here: a run no longer writes a map back unless it changed it, writes
  only the rows from the first one it changed, and reads a map's part with a cheaper
  reader (2,100 and 3,700 a listing before them, 52 million for the 256); and a call
  on another entity no longer writes the caller's map back and reads it again unless
  the callee can reach it (a buy at 250 listings was 3.1 million fuel). The first limit
  a map meets is a run's memory, said in words.
- **Nothing unused costs a byte** of this rung's: the nova, the belt, the grapple and
  the towers are byte for byte what this compiler built before the rung, against the
  same engine. (The engine's `dc0f507761` adds a byte to each declared part, section 6.)
  The coin mod is 119 bytes more, for three things it uses.
- **The in-game run: not run.**

The work is on `rung/10-auction-house` (the PC worktree `rung-8`), pushed to the laptop
as `lane/rung-10`, cut at `a718f60`, built against the engine at `75311fda6`, then
`ff853c495` (E1, E3), `dc0f507761` (E9), `48db360be` (E2) and `14f4618ae2` (the mirror
fix). All builds, tests and clippy
ran on the laptop under the lease; nothing was built on the PC. Nothing was pushed to
`origin`; the engine checkout was never written to. `docs/decisions.md` is not edited:
the calls made are in section 9.

## 1. The engine

**Stage 0** (`side-session-notes/…/rung-10-stage0.md`) found what the plan stood on and
one thing that changed it: **cells never moved.** A var renamed with `was`, removed, or
whose component is removed left its cells where they were, so a map holding items lost
its link to its stacks. The owner decided Q10 on it (A6 wins: removing such a var is a
build error; a rename only once the engine moves cells).

**Asked of the engine, and where each stands.**

| | What | Where it stands |
|---|---|---|
| E1 | A container's layout, so a slot number becomes a section and an index | **In** `ff853c495`; `take` is built on it |
| E2 | A run's item ops checked at the call (fit, rights, the cell cap), applied with the run | **In** `48db360be`; `give` answers `BagFull`, `has_room_for` sees the tick's earlier runs, the 257th cell fails at the line |
| E3 | A held value's kind | **In** `ff853c495`; `take` reads the stack's kind from what it holds |
| E9 | Cells follow their field through a `was` rename (and a removed var's go to lost-and-found) | **In** `dc0f507761`; a var holding items may be renamed |
| E4, E5, E6, E8 | Per-entry sync of a map, a cell budget above 256, mail across worlds, … | The final pass's |

**Found here, before E2** (`side-session-notes/…/rung-10-engine-finding-cell-cap.md`): the
engine refused a run's item batch when it applied, after the run had committed. The
257th listing's cell (`TooLarge`) left a listing in the map whose item never left the
seller's bag, with nobody told; the house's timer then failed at that entry every
minute and expired nothing again. A timer run with 512 item ops (256 listings expiring
at once) was refused as `Malformed`, leaving the mail's parcels without their items.
E2 checks each op at the call; both are measured again on it in section 7.

## 2. The compiler

### Maps [A5]

`[int: V]` in a component's `var` or `sync var`, starting `[:]`. `m[k]` is `V?`;
`m[k] = v` adds or replaces in place; `contains`, `remove`, `count`, `keys`, `values`;
`for k, v in m`. A map is not a value: it can't be copied, passed, returned or written
out with entries, and its key is an `int` (Q11). Each refusal has its words (P0920).

**In a run** a map is rows of one stride side by side (the key, then the value's cells,
eight bytes each), in the order added, with eight bytes before them: how many there is
room for, and whether a loop reads them. A change is made in place when no loop reads
the rows and there is room, otherwise in new rows with room for twice as many, so a
loop reads the rows it began with whatever its body does, and a run that adds a
thousand entries takes under 100 KB where copying at each change took 8 MB. Four small
functions (`find`, `room`, `cut`, `column`) are in a module only when its code calls
them.

**In a part** a map is the engine's `List` of `{ key, value }` records (Q2), its rows
decoded straight into the run's rows and encoded back from them. In a row a player is
`Record { hi, lo }` with the role `Player` at its path (`listings.value.seller`), a
moment an `I64` with the role `Moment`, a stack what it shows (`{ kind, count }`), and
coins a `U64` of 0: the stack or the coins themselves are in the entry's own cell,
`listings/7`. Putting an entry where one holds items or coins fails the run at the line
(Q8): "`listings[next_id]` already holds a listing: putting another there would lose its
item." A put into the entity's 257th cell fails it too: "the entity holds as many cells
as it may: each amount it holds, and each map entry's item or coins, takes one". Taking
an entry out whose cell holds less than its row shows (only an engine fault makes one)
fails the run: "`parcels[id]` shows an item stack its cell doesn't hold: the entry and
its cell disagree".

**Memory.** A mod with a map says in words when a run needs more memory than a run may
have: "this run needs more memory than a run may have: its maps hold too much to read
and write in one run". A mod with no map keeps the allocator's bare trap and its bytes.

**What a run of a map costs, and three cuts.** A run of a component reads every part
of it from the entity into its frame and, when it ends, encodes each part again and
compares the bytes with what it started from, to see whether to write it. For a map
that is the whole map each way: measured at 250 listings, a run that only read the
house's map spent about 1,190 fuel a listing decoding it, 800 encoding it again and
1,650 comparing an unchanged part a byte at a time (3,500 in all; a sell, whose change
ends the comparison at the first byte, 2,150). In a component with a map var, and so in
no older mod:

- The frame keeps which vars the run wrote (a bit a var, set where code writes one;
  `patina-ir/src/frame.rs`). A part none of whose vars was written is not encoded or
  compared. A bit is never cleared during a run, so a part can only be taken for
  changed when it is not, never the other way.
- A map's header (sixteen bytes before its rows) keeps the first row a run changed
  since the rows were decoded, and where each decoded row's bytes were in the part.
  Written back, the rows before that one are their bytes copied: a sell, which adds
  an entry, encodes that entry alone; a buy encodes the rows after the one it took out
  (`patina-ir/src/maps.rs`, `patina-manifold/src/codec.rs`; tested in
  `auction_backend.rs` with an entry added, one replaced and one taken out in the
  middle).
- A part that holds a map is read with a varint reader written out a byte at a time:
  a row's ids and moments are many bytes each, and a loop's own bookkeeping was most
  of a byte's cost.

A read of the house's map at 250 listings is now about 680 fuel a listing, a sell 840.
The rest is the reading itself, which every run of the component pays whatever it
touches; the engine sending a map entry by entry (E4), and a run reading only what it
reads, would be the next cuts.

### Unique values [A6]

A flow pass over each checked body with no other error (`patina-sema/src/unique.rs`).
Each unique part of a local is held, given, given on some paths, a look, or empty; a
struct is given by its parts. Held comes from a call that gives one, `remove`, `split`,
`mint`, a struct of held values, and a parameter of a mod's function, which always
takes (Q7). A look comes from `m[k]`, a loop's value over a map and `values`. `fail` and
`?? fail` hold nothing; a call that takes a value and fails gives it back on its
failure path.

| Code | What | Words |
|---|---|---|
| P0706 | held at a way out | "`item` would vanish here: it's never given to anyone." (b3's) |
| P0720 | a look handed over (a1) | "`listings[id]` only gives a look at the listing, but `sold.item` is handed to the buyer below." |
| P0721 | a given place used (a3) | "`sold.item` was given to the buyer above, so it can't be used here." |
| P0722 | given on one branch | "`item` might be gone here: it was given away on one branch above." |
| P0723 | given in a loop | "`item` is given on every turn of the loop, but there is only one." |
| P0724 | held across a wait | "`item` is held across this wait, and a wait ends the run: hand it on before waiting." |
| P0725 | a closure hands over | "a closure only computes: `x` can't be handed over in it" |

A loop's body runs once in the pass unless it changes what is held at its top, and a
body with nothing unique is not walked, so the depth tests (call K) hold.

### Requests [A7]

`on request name(player: Player, …)`: the sender first (a player when no type is
written), then `int`, `float`, `bool`, `string` or a plain enum (P0512, P0513). The
backend declares each (`RequestDecl`: its component's base part, its name, the most bytes
its values take in either form, the default rate) and the entity system hears host
event `Request`. The record's sender (two big-endian halves), entity (by durable id),
component (type id) and name are read; one function for the whole mod decodes the
values from client code's postcard or a screen's `BindingValue`s, each checked, and a
request that is not exactly the handler's is dropped. The sender is found, `with` is
checked on their body, and the handler runs in its own nested run.

### Items

`take(slot)`: the bag's layout turns the slot into a section and an index (E1),
`amounts.lift` takes the whole stack into the run or says the slot is empty, and the
stack's kind and count are the held value's (E3, `held-value`). `has_room_for`:
`containers.room-for`, which reads through the tick's drafts (E2). `give`: `amounts.place`
into the body's root container; the engine's no room at the call (E2,
`other("no-room")`) is `BagFull`, and the stack is still the run's. A bag whose access
list refuses the mod fails the run: "the bag doesn't let this mod take items out of it
(its layout's access list)", or "… put items in it …". `ItemStack.kind`, `.count`,
`Item.name` (the kind's key, Q4), `Player.online`.

### Frames across a call on another entity

A run works on copies of its entity's parts (frames). Across a call on another entity
they went to the host before the call and were read again after whenever the callee's
code could reach beyond its own entity, and an amount's call counted as reaching
anywhere. So a buy, which calls the buyer's purse (`withdraw`) and the world's mail
(`send_coins`), wrote the house's whole map back and read it again twice: 137k, 1.26M
and 3.1M fuel at 10, 100 and 250 listings.

Now (`patina-sema/src/access.rs`): an amount's call or a map entry's cell runs no code
of a mod's, so it marks a body as touching everything of its own run, not as reaching
elsewhere; and a summary says what the code a body reaches on other entities may touch
there (the mod's components, closed over its calls on other entities), or that it may
touch anything (a trait call, a function with no summary). Such a callee's guard is
given the caller's frame table and answers yes only when the call is on the caller's own
entity or the caller holds a frame of one of those components. Lowering passes the table
to those guards alone, so no other call's bytes change. Two backend tests
(`crates/patina-db/tests/access.rs`): a relay that lights a lamp on another entity
leaves a switch's frames alone; the same call from a panel that needs a lamp still
shares them. A buy is now 28k, 212k and 522k fuel (section 7).

### Everything else

- `break` and `continue`, as a statement, after `??` and as a `match` arm's way out [M8].
- `Moment` and `now()`: `world-time.now-ms`; `Moment ± time` rounds to the millisecond
  and saturates; `Moment - Moment` is a time.
- Players compare by their lasting ids. A player read from a map is their id until
  their body is needed, then found as a kept player is, only in a mod whose vars keep
  players.
- An amount compares with a number (O7).
- Failing with values: `fail .too_poor(listing.price)`, matched, passed up by `try`,
  dropped by `??` [A1, A3]; a host function can fail (`give … fails BagFull`).
- `split` of a value the run holds can't fail; asking for more than it holds fails the
  run, saying both numbers (Q1): "`payment` holds 50 coins and can't give 51."
- a2: "`sold.price * fee` can have decimals (5% of 50 is 2.5), but coins split into
  whole numbers." at `fee`, with the round fix (Q12).
- `look` is the prelude's word only (Q7). `if let p: Player with CoinPurse = to`
  narrows a player that is always there.
- `count(test)` on a list.

## 3. Saves and reload

The reload shape records what one of a kind each var holds. Removing a var that holds
items or coins, or removing its component, is an error (P0975) and the save is not
written (the engine would send what they hold to lost-and-found, E9). So is moving such
a var between `var` and `sync var`, or changing it so that it starts again or no longer
holds them: "`listings` holds items: moving it to another audience starts every copy of
it again empty, which would lose them." Renaming it with `was` applies live: its cells
follow it (E9). A map holding nothing of the kind is removed with the warning any var
gets. Lists convert element by element, so a field added to a map's value applies
live, at its kind's zero (a struct's fields have no defaults yet, so the engine's new
element defaults, E9a, are not used). Not caught: an edit that makes an entry
unconvertible (a case taken out of an enum in it) resets the whole map in the engine
and leaves its items in cells no entry names (`docs/limits.md`).

## 4. The done checks

**The whole run**, at `cdd7f28` on engine `14f4618ae2` (E2, with the engine's mirror
fix), under the lease and alone (`~/patina-logs/r10-final.log`; `r10-final.sh` does in
this rung's lane what `patina-verify` does):

| Check | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| The compiler's tests | 650 passed, none failed (575 at rung 9's end) |
| The ladder | holds at 19 / 15 / 24 / 14 |
| Clippy over the compiler's workspace, warnings denied | clean |
| The engine end-to-end suite, at dev | 94 passed of 94, in 17 test binaries (77 in 15 at rung 9's end) |
| Rung 8's cost gates at release, pinned | all hold (a call across mods 1,520 fuel against 1,500 with its tenth, as at rung 9) |
| Rung 9's load test at release, pinned | 4 passed |
| Rung 10's load tests at release, pinned | the house's and the maps' 3 passed, within their pins |

(The same run at `6cc875a`, before section 2's cuts to a map's runs, on `48db360be`:
649 compiler tests, everything else the same. The mirror warning of section 10 was
logged ten times in one run of the auction's tests on `48db360be`, and not at all on
`14f4618ae2`.)

**Defects of this compiler found end to end and by the whole run, all fixed here:**

- **A split of 0 coins failed the run.** The engine refuses to mint, take or split 0,
  and the example splits a 5% fee, which is 0 on any price under 10: the purchase
  failed, and the engine reported the run as ending unbalanced. Now none of an amount
  is a held value of the glue's own (`8934162`, call 28). Found by
  `a_restart_keeps_the_house` and `nothing_is_made_or_lost` (a purchase at 9).
- **A script nested past the parser's limit crashed the build** (a stack overflow where
  P0101 is due), since `f8aa20c`: the build copies each checked body whole, and the
  statement's derived copy widened with the map statements. The copy is now written
  out a kind a function (`da0aca0`). The per-stage runs had not run the driver's tests;
  the whole run did, and a bisect found the commit.
- **A cell that holds less than its entry shows was said to be "held by another run
  this tick"** (`ce94465`): it now says the entry and its cell disagree.
- **A buy wrote the house's whole map back and read it again around both of its
  calls** (`ce94465`, section 2): five times less fuel at 250 listings.

**Found of the engine** (section 1): the 257th cell and a run of more than 64 item ops
were refused when the items applied, after the run had committed. E2 fixed both; the
tests that showed them now hold the right behaviour, and nothing is marked TODAY.

**Learned about the test server** (no defect): players fall through a world with no
floor and out of a stall's reach (requests refused `OutOfRange`); a test client's
identity is the order it joins a server in, so a player who quits comes back only
through a restart, everyone rejoining in the same order; the cost ledger is a window of
600 ticks, so a run is measured alone in a quiet window; an amount's burn reaches the
item ledger only as an aggregate written later.

**Clippy over the end-to-end crate** is not part of `patina-verify` and is not clean:
notes in files this rung did not write (`koth.rs` 358 and 237, `fields.rs` 279,
`frost.rs` 314, `towers.rs` 759 and 1223, `grapple.rs` 371, `counter.rs` 46, `freeze.rs`
208 and 928). This rung's files there (`auction.rs`, `auction_load.rs`, the probe) are
clean.

**Not run:** the in-game run.

## 5. In the game

Not run.

## 6. Costs: bytes

Measured in `crates/patina-db/tests/auction_house.rs`, a shipped mod (a component
without its names), against `0725a3d95`, and held there to the orchestrator's gates (Q15;
`specs/rung-10.answers.md`, "Byte gates at the rung's end"), asserted as "at most".

| What | First use | A further one | Gate, first / further | The spec expected |
|---|---|---|---|---|
| a map of struct rows (set, get, remove, loop, values) | 3,225 | 1,948 | 3,547 / 2,142, re-set: the marks of written vars, the header's two fields and the unchanged-rows copy, and the second varint reader, only in mods with maps | 2,000 to 3,500; 800 to 1,500 |
| a further `m[k] = v` | 296 | | 325, re-set: the marks of written vars, the header's two fields and the unchanged-rows copy, and the second varint reader, only in mods with maps | 40 to 150 |
| `count(test)` | 313 | | 323 | about 110 and the closure |
| player equality (against an int compare) | 12 | | 13 | about 20 |
| a request handler | 2,042 | 467 | 2,246 / 513, re-set: one decoder shared by every handler | 800 to 1,200; 200 to 400 |
| `take(slot)` | 2,461 | | 2,708 | 900 |
| `give(stack)` | 1,074 | | 1,164 | 500 |
| `has_room_for(stack)` | 1,335 | | 1,449 | 300 |
| `now()` and moment arithmetic (against an int) | 254 | | 279 | about 80 |
| failing with values (against a plain enum) | 11 | 24 a `fail` | 12 / 26 | 40 and 20 a `fail` |
| the example with its purse and mail, shipped | 45,342 (55,876 with names) | | 48,183 | 45,000 to 60,000 |

The gates that rose past stage 7's, each for its cause, re-set by the orchestrator: a
request handler's first use (the one decoder of both forms, shared by every handler: a
further one fell from 729 to 467); a map's first use (the words for a run out of memory,
then the three cuts to a map's runs of section 2: about 870 bytes more for 2.5 to 4.7
times less fuel at 250 listings), and with the cuts a further map and a further
`m[k] = v`.

A map's run being cheaper (section 2) cost a map's first use 873 bytes (2,352 before),
a further map 279 and a further `m[k] = v` 48: the marks of written vars, the header's
two more fields, the copy of unchanged rows and the second reader; the example's mod
1,539.

Where they are over: a map's first use carries the words for a run out of memory (about
100 bytes) and a row codec per value type; a request's first use, the one shared decoder
of both forms (a further one is its table, 467); `take` walks the bag's layout to find a
slot's section, writes the slot's reference in postcard and reads the held stack's kind
and count back (four host calls); `has_room_for` writes the container's reference and the
stack's kind for `room-for`; a moment's first use is the clock's import and its
saturating arithmetic.

**Nothing unused costs a byte.** Measured against the same engine, the nova and the belt
(`freeze_backend.rs`), the grapple (`grapple.rs`) and the towers (`rung10_bytes.rs`)
are byte for byte what this compiler built at `11e5edc`, before this session's
changes; and that commit's were byte for byte what `a718f60` built, against the
engine of their day. The engine's `dc0f507761` ends each component declaration with its
collections' default records (E9a), a byte a declared part: the nova 39,925 (+30), the
belt 29,878 (+18), the grapple 26,105 (+15), the towers 75,664 (+66), the coin mod +18.
The pins say so. The coin mod is 119 bytes more of this rung's own (35,182): 6 in its
reload shape (`balance` holds coins: Q10's rule applies to it), 6 in two guards (its
purse's functions that use only amounts now stay on their entity, and the guards compare
the two entities), and 107 for none of an amount (a split of 0 coins gives none instead
of failing the run, section 4).

## 7. Load, measured

Measured end to end on `0725a3d95` by the engine's cost ledger, each run alone in its
600-tick window (`e2e/manifold/tests/auction.rs`,
`the_house_under_load_and_its_257th_listing`): one seller, the example's
`max_per_seller` raised to 1,000 so one seller can list 256. Fuel is the same in either
profile but for the auction's runs, which are about 2% less at release (their host
calls; the maps' runs are the same to the unit); it is pinned in the test at the dev
figures plus a tenth (`PINNED`). In brackets, what each was before section 2's three
cuts.

| Run | 10 listings | 100 | 250 | The spec expected (10 / 100 / 250) |
|---|---|---|---|---|
| `sell` | 12,154 (24,834) | 86,072 (215,756) | 210,612 (538,611) | 6,000 / 12,000 / 22,000 |
| `buy` | 14,409 (28,065) | 80,828 (211,557) | 192,918 (521,962) | 15,000 / 22,000 / 35,000 |
| the minute's timer, none due | 8,690 (37,491) | 77,588 (365,745) | 193,855 (920,231) | 3,000 / 8,000 / 15,000 |
| the minute's timer, all 256 due | | | 19,128,508 (51,813,009) | 350,000 at 250 |
| the mail giving 256 back | | | 455,463 (547,775) | 60,000 at 250 |
| the mail, empty | 1,122 (1,432) | | | |

**Times**, at release, the test binary pinned to four cores and the lease held alone.
The engine's ledger reads 0 for a run's own wall time on this engine, so these are the
wall time of the tick the run ran in, whole (an idle tick of the test server is about
2.5 ms):

| The tick of | 10 listings | 100 | 250 |
|---|---|---|---|
| a `sell` | 2,974 us | 3,150 us | 3,407 us |
| a `buy` | 3,059 us | 3,239 us | 3,322 us |

They hardly moved when the runs' fuel fell to two fifths (2,978, 3,143 and 3,324 us for
a sell before): at the rate the engine documents (1.6 to 1.9 x 10^10 units a second), a
sell's 210,612 fuel at 250 listings is about 12 us of the guest's own time. What a tick
carries over the idle one is mostly the host's: writing the part back, sending a synced
map of 250 listings to the players who see it, the item ops. The fuel is what a mod's
budget counts, and is pinned; the times are not.

**Why still more than the spec's expectation.** It expected about 40 fuel a row each
way to read and write the map. A listing's row (its key, the seller's two 64-bit
halves, the stack's kind as text and its count, the price, the end) is about thirty
varint bytes, and reading it is about 680 fuel; every run of the house pays that for
every listing, whatever it touches. Writing back is now small for a sell (one row) and
a buy (the rows after it), and nothing for a run that changes nothing. The timer with
every listing due is still worse than linear: each of the 256 `send_item` calls onto
the world's mail is a run of the mail that reads its whole map of parcels, which grows
to 256 (75,000 fuel a listing, a fifth of a mod's tick budget for the one run). The
engine sending a map entry by entry (E4), and a run reading only the entries it reads,
are the fixes left.

**Before this rung's frames change**, a buy was 137,637, 1,255,667 and 3,145,722 fuel
(it wrote the house's map back and read it again around both of its calls).

**Maps, measured** (`e2e/manifold/tests/auction_load.rs`, one map a component, filled
and read by requests; pinned there the same way):

| Map | Entries | Part | A run reading one key | A run looping over all |
|---|---|---|---|---|
| `[int: int]` | 1,000 | 3,877 B | 143,709 (336,846) | 181,744 (368,896) |
| `[int: Entry]` (an int, a moment, an int) | 1,000 | 11,846 B | 327,202 (863,161) | 377,217 (907,191) |

| An int map at | Part | A run reading one key | A run adding a thousand |
|---|---|---|---|
| 1,000 | 3,877 B | 254,888 (448,025) | 27,389,744 |
| 4,000 | 15,877 B | 1,034,883 (1,822,020) | 81,797,765 |
| 16,000 | 79,495 B | 4,904,547 (8,661,168) | 299,741,294 |
| 65,536 | 376,712 B | 22,539,434 (39,868,934) | 1,199,810,410 |

(The one-key run at 1,000 differs between the two tests: the first reads the key 500 of
a map filled 200 at a time, the second the key 1 of one filled in one run. Adding a
thousand barely changed: finding a key looks through the entries in order, so each
`m[k] = v` of a new key passes every row; a map's own index would be the cut there.)

**The first limit.** The engine sets no limit on a part's bytes. An int map held 65,537
entries (376,718 B) with no refusal. A map of sixteen-int rows grown 2,000 entries a run
was first refused at 96,000 entries (a 4,755,686-byte part; 98,000 before the table of
decoded rows, four bytes a row) by a run's memory, 64 MiB, which holds the part as it
came, the rows and the part going back: "entity_events ·
Wides.request fill failed: this run needs more memory than a run may have: its maps hold
too much to read and write in one run (strike 1 of 3)". The map was as it was after (the
refused run changed nothing), and read again. Fuel is the limit a creator meets long
before: a run reading one key of an int map passes a mod's tick budget near 290,000
entries, and adding a thousand entries to one of 4,000 already takes most of it.

**The 257th listing.** 256 is the most cells an entity holds. With E2 the 257th `sell`'s
put is refused at the call; the run fails at the line and nothing of it happens: the
seller keeps the apple and is told nothing, the house holds 256, and the problem says
"AuctionHouse.request sell failed: the entity holds as many cells as it may: each amount
it holds, and each map entry's item or coins, takes one (strike 1 of 3)". A day on, the
timer expires all 256 as before. (Before E2 the put was refused only when the items
applied, after the run: section 1.)

## 8. Ladder

19 parse, 15 check, 24 mistakes, 14 compile (`docs/ladder.md`), each up: the auction house
and the questbook parse; the auction house checks and compiles with its stand-ins; a1,
a2 and a3 pass.

## 9. Calls made

For `docs/decisions.md`, which this rung did not edit. Q1, Q2, Q4, Q7, Q8, Q10, Q12 and
Q14 are the answers, built; the rest are mine.

1. A map's entries are in the order added; setting a key that is there keeps its place.
2. A map is read by its keys; it is not a value (P0920).
3. A change to a map is made in place unless a loop reads its rows (in new rows then).
4. A map value that is one of a kind is kept in the entry's cell `<var>/<key>`; its row
   shows a stack's kind and count, and coins as 0.
5. Q8's words; for coins "already holds coins: putting more there would lose them."
6. A player in a row is their id; found when their body is needed, only in a mod whose
   vars keep players.
7. A request's sender with no written type is a `Player`; a string a request carries is
   at most 256 bytes; a screen sends an int or a case as `U16`/`U32`, a float as `F32`.
8. A request that does not decode is dropped silently in this rung (its warning is the
   final pass's).
9. A value held across a wait is an error (P0724): a wait ends the run.
10. `remove(k)` may stand alone as a statement.
11. A unique part of a struct is said by its path (`sold.item`); each place is said once,
    whatever the rule.
12. "might vanish" for a value given on one branch only, at a way out.
13. `if let x: T with C = v` narrows a player or entity that is always there.
14. A host function that fails gives its status first, as a mod's does.
15. A fault's text may be worked out by the run (`Inst::Fault`'s `text`).
16. a2's example only for a setting that is a fraction beside an int; a whole number
    written out counts as an int; `/` on ints stays P0304.
17. Q10 covers removing the component too; a refused save is not written.
18. A type's name in a reload shape or a ledger row has no space.
19. `split` of a held value: the run's fault says both numbers.
20. An amount can't be a struct's field yet (structs are declared before amounts).
21. With E9, a var that holds items or coins may be renamed with `was`; moving it
    between `var` and `sync var`, or changing it so that it starts again or no longer
    holds them, is P0975 like removing it.
22. An amount's call and a map entry's cell run no code of a mod's: they don't make a
    body reach beyond its entity.
23. A call on another entity sends the caller's frames to the host only when it is on
    the caller's entity or the callee's code can touch a component the caller holds a
    frame of; the frame table goes only to the guards that need it.
24. A map entry whose cell holds less than its row shows fails the run that takes it
    out, in its own words; "held by another run" only for the engine's `busy`.
25. A mod with maps says in words when a run runs out of memory; a mod without keeps
    its bytes.
26. `give` turns the engine's `no-room` into `BagFull`; a bag that refuses the mod fails
    the run in words, for `take` and `give`.
27. A map entry's put has a glue function of its own (only in mods with map cells), to
    say the cell cap in words that name map entries.
28. None of an amount is a held value of the glue's own (the handle 0): a mint, a take
    or a split of 0 gives it without asking the engine, which refuses 0; a put, a burn
    or a merge of it does nothing; merging into it fails the run. So a split of 0
    coins, as a 5% fee on 9, can't fail the run (Q1).
29. In a component with a map var, the frame marks the vars a run wrote, and a part
    none of whose vars was written is not encoded or compared at the run's end.
30. A map written back copies the bytes of the rows before the first one the run
    changed: its header keeps that row and where the decoded rows' bytes were.
31. A part that holds a map is read with a varint reader with no loop; a part with no
    map keeps the smaller one.

## 10. The engine's list

The mirror check after the walk (found here, with E2; `side-session-notes/…/rung-10-
engine-finding-mirror.md`): since a run's item ops apply inside the tick, every tick
that moved coins in a purse logged "a mod wrote mirror field `…coin_purse--owner.balance`"
although no mod wrote it. **Fixed** by the engine session in `a581c27e5f` and
`14f4618ae2`. Then E4
(per-entry sync of a map's changes; today a run that touches a map reads it whole, and
writes back from its first changed row), E5 (a cell budget above 256 an entity), E6 (mail across worlds), the
request-drop line in the script log, and the cost ledger's wall time for a run (it reads
0 here, so section 7's times are a tick's). For tests: a test client keeps no identity
across joins (`OfflineIdentity::from_seed([joined; 32])`, the join's order on the
server), so a player who quits can come back only through a restart, rejoining in the
same order; a `join` with a kept identity would let a test do it in place.

## 11. Not built

`m[k, or: d]`, `+=` through a key, keys other than `int`, maps of maps or lists, a map in
a struct or as a value; an amount in a struct; a struct field's default; a creator's
`look`; a `Moment` in text or as a setting; requests from client code this compiler
builds, screens; the request-drop warning; translated item names (C11); reading only the
entries of a map a run reads, and writing back only the entries that changed (the rows
after the first changed one are encoded again); an index for a map's keys.

## 12. Commits

`1c69d35` syntax · `d84f9d6` break/continue · `9de17b8` moments, players, amounts,
failing with values · `f8aa20c` maps, requests' signatures, held split, a2 · `5d31810`
unique values, a1/a3 · `5b6663e` map cells, Q8, kept players, interpreter amounts ·
`3216a8b` map parts and roles · `01eba40` requests, now(), online, stack reads ·
`4a30057` Q10, lists convert · `7804139` ladder and stand-ins · `b013e32` costs ·
`9585636` moments saturate, test mod data · `57fe119` maps in place · `11e5edc` item calls,
one request decoder · `f6d7e60` Q10 with E9 · `ce94465` frames across calls, words ·
`2cc3ac1` items on E2 · `8934162` none of an amount, item calls' bytes · `e2a2180` end to
end · `da0aca0` a statement's copy, small a level · `9968e7f` the probe · `6cc875a` fmt ·
`a66f0a0` this report and `docs/limits.md` · `6971c2c` a map's runs cheaper · `cdd7f28`
the load tests pinned again · and the commit with this report's update.
