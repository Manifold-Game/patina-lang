# Corpus index

Generated from the design sketchbook by `tools/export_corpus.js` from `design/sketchbook.html`. Do not edit by hand: change the sketchbook and export again.

## 1. Locked door (`scripts/01-door`)

Someone in their first hour in the studio. A plain door needs no code at all (a Hinge, plus one wire from `use` to `hinge.toggle`), so they script the part only code can do: a door that opens for players carrying the right key, and for anything else that's allowed through.

- `scripts/01-door/locked_door.pta` (locked_door.pta)
  - mistake `k1`: line 7, `@base:brass_kye`: There is no item named `base:brass_kye`.
  - mistake `k2`: line 9, `player`: `player` could be any entity, but this block calls `player.tell` and `player.inventory`, which only players have.
  - mistake `k3`: line 11, `toogle`: `Hinge` has no function named `toogle`.
- `scripts/01-door/hinge.pta` (hinge.pta · base library)
  - mistake `h2`: line 7, `90`: `open_angle` is used as an angle, but `90` is a plain number.
  - mistake `h1`: line 17, `open`: `open` already belongs to `Hinge`.
- (B side · Python-style: a rejected syntax shown for comparison, not exported)

## 2. Coin pickup and score (`scripts/02-coin`)

Someone in their first hour, making a coin hunt. Coins are scattered around the map; touching one adds to your total, and the HUD shows it.

- `scripts/02-coin/coin.pta` (coin.pta)
  - mistake `c3`: line 4, `0.5`: `value` is passed to `earn`, which takes an `int`, but `0.5` has decimals.
  - mistake `c1`: line 7, `player`: `player` might not have a CoinPurse.
  - mistake `c2`: line 8, `balance`: Only CoinPurse can change `balance`, and coins can only be minted or merged, never added to.
- `scripts/02-coin/coin_purse.pta` (coin_purse.pta)

## 3. Round-based minigame (`scripts/03-minigame`)

Someone a few weeks in, making a team minigame for friends. Players gather, a countdown runs, two teams fight over a hill, the winner is announced, and it starts again.

- `scripts/03-minigame/king_of_the_hill.pta` (king_of_the_hill.pta)
  - mistake `m1`: line 14, `waiting`: `.waiting` doesn't say which enum it comes from.
  - mistake `m2`: line 63, `1`: `time_left` is a time, but `1` has no unit.
  - mistake `m3`: line 59, `shout`: `Style` has no `shout`.
- `scripts/03-minigame/compare/nowait.pta` (without wait (comparison): an option a decision rejected, shown to compare; it parses and is not checked)

## 4. Tower defense (`scripts/04-tower-defense`)

Someone making a tower defense map for friends. Enemies walk a road from a cave to the castle, players build towers that shoot them, and the waves grow until the castle falls or wave 20 is beaten.

- `scripts/04-tower-defense/tower.pta` (tower.pta)
  - mistake `t1`: line 13, `fire_rate`: `every` takes a time, but `fire_rate` is a rate (per second).
  - mistake `t2`: line 18, `Health`: `max_by` needs something it can compare, but `foe.Health` is a component.
  - mistake `t3`: line 21, `target`: `target` might be none: there may be no enemy in range.
- `scripts/04-tower-defense/enemy.pta` (enemy.pta)
- `scripts/04-tower-defense/waves.pta` (waves.pta)
  - mistake `t4`: line 32, `while`: This loop never waits, so it would run forever in one tick.

## 5. Auction house (`scripts/05-auction-house`)

Someone running a survival server who wants a player market. Sellers list an item at a price, buyers pay it, the house keeps a small fee, and listings expire after a day. It has to survive restarts, and it must never duplicate an item or lose a coin.

- `scripts/05-auction-house/auction_house.pta` (auction_house.pta)
  - mistake `a1`: line 59, `listings`: `listings[id]` only gives a look at the listing, but `sold.item` is handed to the buyer below.
  - mistake `a2`: line 63, `fee`: `sold.price * fee` can have decimals (5% of 50 is 2.5), but coins split into whole numbers.
  - mistake `a3`: line 66, `item`: `sold.item` was given to the buyer above, so it can't be used here.

## 6. Growing crops (`scripts/06-crops`)

Someone adding a magic crop to a survival world: a flower that only grows at night near water, glows when grown, can be picked for petals, and slowly spreads. Thousands of them may be planted, and players expect farms to keep growing while they're away.

- `scripts/06-crops/nightbloom.pta` (nightbloom.pta)
  - mistake `b1`: line 10, `5`: `block.stage` is `0..4` (nightbloom.block.ron), so it can never be 5, and `block.stage += 1` below could go past 4.
  - mistake `b2`: line 7, `var`: Blocks keep their state in their definition, not in the script.
  - mistake `b3`: line 24, `tell`: `petals` would vanish here: it's never given to anyone.
- `scripts/06-crops/nightbloom.block.ron` (nightbloom.block.ron)

## 7. Creature behaviour hook (`scripts/07-creature-hook`)

Someone giving a creature a personality: a magpie that steals shiny things players drop, carries them to its nest and hides them, and befriends anyone who gives it gold. The engine's brains (data files) already handle seeing, choosing, moving and carrying; this person needs the two or three things data can't say.

- `scripts/07-creature-hook/magpie.pta` (magpie.pta)
  - mistake `g1`: line 18, `drop_here`: `shininess` is a consideration (magpie.brain.ron), so it can only work things out, not change anything.
  - mistake `g2`: line 25, `return`: `hide_treasure` is a task: every way out says how it went.
- `scripts/07-creature-hook/magpie.brain.ron` (magpie.brain.ron)
  - mistake `g3`: line 17, `shinyness`: magpie.pta has no `shinyness`.
- `scripts/07-creature-hook/magpie.memories.ron` (magpie.memories.ron)

## 8. Grappling hook (`scripts/08-grapple`)

Someone adding a grappling hook to a parkour experience: aim, press Grapple, and get pulled to the wall you're looking at for as long as you hold it. Players are on laggy connections, so it has to feel instant on their own screen, while the server stays in charge and everyone else sees the rope.

- `scripts/08-grapple/grapple.pta` (grapple.pta)
  - mistake `q1`: line 18, `make_noise`: `make_noise` only happens on the server, and this handler is `predicted`: it also runs on the player's machine.
  - mistake `q2`: line 15, `wait`: `predicted` code can't `wait`.
- `scripts/08-grapple/grapple_rope.pta` (grapple_rope.pta)
  - mistake `q3`: line 10, `anchor`: Client code can only change how things look.
- `scripts/08-grapple/actions.ron` (actions.ron)

## 9. Two mods that never met (`scripts/09-freeze-spell`)

Two authors who have never heard of each other. One makes Frostcraft, with a Frost Nova that freezes everything around the caster. The other makes Beltworks, with conveyor belts. A server runs both, and players expect the nova to stop the belts. Neither author can change the other's mod.

- `scripts/09-freeze-spell/frost_nova.pta` (frost_nova.pta)
  - mistake `r1`: line 14, `beltworks`: frostcraft doesn't depend on beltworks.
- `scripts/09-freeze-spell/base__freezable.pta` (base/freezable.pta)
- `scripts/09-freeze-spell/beltworks__conveyor.pta` (beltworks/conveyor.pta)
  - mistake `r2`: line 11, `int`: `is_frozen` must return `bool`, as `Freezable` says.
- `scripts/09-freeze-spell/mod.toml` (mod.toml (both))
- `scripts/09-freeze-spell/beltworks__conveyor.block.ron` (beltworks/conveyor.block.ron)

## 10. Scatter brush and door gizmo (`scripts/10-scatter-brush`)

A level builder who wants studio tools of their own: a brush that paints trees onto terrain (spaced out, never on steep slopes or water), a brush that paints layered rock, and handles on the door from script 1 so its swing can be dragged in the viewport instead of typed. None of it runs in the game; all of it must undo cleanly and preview before committing.

- `scripts/10-scatter-brush/scatter_trees.pta` (scatter_trees.pta)
  - mistake `s1`: line 16, `set_block`: In a brush, edits go to the stroke: `edit.`
- `scripts/10-scatter-brush/strata.pta` (strata.pta)
  - mistake `s2`: line 9, `edit`: `cell` only works things out: return the new block instead.
- `scripts/10-scatter-brush/hinge_gizmo.pta` (hinge_gizmo.pta)
  - mistake `s3`: line 8, `open`: Handles set settings (`let`), and `open` is state (`var`).

## 11. Questbook (`scripts/11-questbook`)

A pack maker building a long progression in the style of FTB Quests: chapters of quests laid out on a map, each with tasks (collect, kill, visit), dependencies and rewards, progress shared by a party, and other mods adding their own kinds of task. Hundreds of quests, written by designers, not programmers.

- `scripts/11-questbook/questbook.pta` (questbook.pta)
- `scripts/11-questbook/tasks.pta` (tasks.pta)
  - mistake `u1`: line 17, `seen`: `counts` only works things out: the questbook keeps the progress.
- `scripts/11-questbook/harvest.quest.ron` (harvest.quest.ron)
  - mistake `u2`: line 9, `night_gardener`: first_seeds requires night_gardener, which requires first_seeds.
- `scripts/11-questbook/progress.pta` (progress.pta)
- `scripts/11-questbook/quests.pta` (quests.pta)
- `scripts/11-questbook/rewards.pta` (rewards.pta)
- `scripts/11-questbook/assets.txt` (assets.txt)

## 12. Frost staff (`scripts/12-frost-staff`)

A creator making their first spell. It lands on whatever the caster is aiming at, if it can be affected, buffs the caster, and has a cooldown.

- `scripts/12-frost-staff/frost_staff.pta` (frost_staff.pta)
  - mistake `f1`: line 16, `target`: `target` might be a dropped item or an arrow, which can't take effects.
  - mistake `f2`: line 17, `5s`: This argument needs its label.
- `scripts/12-frost-staff/match.pta` (players get less (match))
- `scripts/12-frost-staff/frost_staff_predicted.pta` (frost_staff_predicted.pta)
