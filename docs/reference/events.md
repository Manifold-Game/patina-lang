# Events and handlers

There is one event concept: `event` declares one, `emit` raises it, and `on` reacts to it.
The engine's events (`use`, `touch`, `player_joined`) are ordinary events, and so are
timers (`on every 2s`).

## Declaring and raising

`event opened` declares an event; `event hit(by: Entity, damage: int)` one with values.
`emit opened` raises it, and `emit hit(foe, damage: 5)` gives its values as a call's
arguments. An event carries what a call between mods carries: numbers, quantities,
bools, strings, enums, places, entities, players, assets, things found through a trait,
a struct's trait value, lists and maps of them, structs of them and any of them that may
be missing; not a `text` or a unique value, an amount or an item stack (P0511).

`emit` never runs handlers inside the emitting code. They run after the run that
emitted, later in the same tick or in the next, each as a run of its own. A run that
fails raises nothing: its events are dropped with the rest of it.

An event reaches handlers in its own mod: the component's own (`on opened`) and those of
components that need it (`on hinge.opened`). It reaches other mods only when it is a
`pub event`. An event's values are capped by the engine at 4,096 bytes, and one mod's
raises in one tick at 4,096 events and 1 MiB.

## Handlers

`on event { … }` or `on event(values) { … }` runs when the event happens.

- **Own events** are plain: `on use`, `on touch`, `on opened`.
- **A needed component's events** go through its name: `on hinge.opened`. So do the
  engine's events of a part it needs: `on brain.activity_changed` with
  `needs brain: Brain`, `on mover.arrived` with `needs mover: PathFollower`.
- **A placed thing's events** go through the setting that points at it:
  `on start_button.pressed`.
- **A trait's events** go through the trait, when other mods can name it (a `pub trait`,
  or a dependency's): `on Watched.changed(thing: Watched)`. It runs on the entity that
  raised the event, given the thing that offers the trait there, whichever mod's
  component that is. A component that offers the trait raises it with `emit changed`, as
  its own event. A trait's event carries the values the trait declares for it (`event
  power_changed(on: bool)`): the offerer raises it with them (`emit
  power_changed(state)`), and a handler is given the thing, then the values
  (`on Powered.power_changed(thing: Powered, state: bool)`). Only server code hears one.

A handler's values are matched by position; their names are the handler's own. On an
engine event, a type on one filters: `on use(by: Player)` runs only when a player used
the thing, and `on touch(other: Player with Purse)` only for players carrying a `Purse`.
A mod's own events filter the same way: where `died` gives `by: Entity`, `on
health.died(by: Player)` runs only when `by` is a player's body, and is given the
player. So does a trait's event: `on Alarm.rang(thing, by: Player, loud)`. Client code
hears only `sync` events, which never carry an entity, so there is nothing there to
narrow. When several handlers of a component hear one event, the most specific runs,
and none runs if none fits. A handler has no `where`: a condition on values is its first line
(`if … { return }`).

```patina
component Hinge {
    var open = false
    event opened
    event closed

    pub fn toggle() {
        open = !open
        if open { emit opened } else { emit closed }
    }
}

component Porch {
    needs hinge: Hinge
    var visitors = 0

    on use(by: Player) {
        hinge.toggle()
    }

    on hinge.opened {
        visitors += 1
    }
}
```

A handler can't fail, and a handler whose code waits runs that code as a task its event
starts ([Waits and tasks](waits-and-tasks.md)). A function can't be named like an event
its component handles.

## The engine's events

The host's prelude lists every event with its values. The common ones:

| Event | Heard by | Values |
|---|---|---|
| `use` | a component on the thing used | `(user: Entity)` |
| `touch` | a component on the thing touched | `(other: Entity)` |
| `player_joined`, `player_left` | a world's components | `(player: Player)` |
| `player_entered_realm` | a realm's components | `(player: Player)` |
| `team_joined`, `team_left` | the realm's components | `(team: Team, player: Player)` |
| `given` | a creature given a stack | `(stack: ItemStack, by: Entity)` |
| `picked_up`, `killed` | the picker, the killer | |
| `press`, `release` | components on the presser's body | `(@action)`, `(@action, held: time)` |
| `placed`, `broken` | a block's code, for its own cell | `(by: Player?)` |
| `neighbour_changed` | a block's code, for a cell a face away | `(at: BlockPos, was: Block, now: Block, by: Player?)` |
| `brain.activity_changed` | a component that `needs brain: Brain` | `(from: Activity?, to: Activity?)` |
| `brain.target_changed` | a component that `needs brain: Brain` | `(from: Entity?, to: Entity?)` |
| `mover.arrived` | a component that `needs mover: PathFollower` | none |
| `dawn`, `dusk` | a world's components | none |
| `settings_changed` | a component whose settings changed | `(why: SettingsChange)` |
| `load` | a component that lost a paused call | none |
| `frame` | a client component, each frame | `(dt: time)` |
| `device_changed` | a client component, on the frame the player's device changed | `(to: Device)` |
| `screen_closed` | the components of what the screen is about: the entity's, the team's, the world's; for anything else, the player's body | `(player: Player, screen: Screen)` |

A handler of a block's or a brain's event names as many of its values as it wants, in
order: `on placed` and `on placed(by: Player?)` both hear a block placed.

## Timers

`on every interval { … }` runs its code on a repeating timer for as long as the component
exists. `on tick { … }` is a timer of one tick.

- The interval is a `time`, and may come from settings: `on every 1 / fire_rate` (one over
  a rate is a time). It is read once each run, before the code, so a changed setting is
  felt at the next run.
- An interval that isn't a time above zero means the code doesn't run; a warning says so
  where the interval is written, and the timer looks again a second later.
- Each timer's first run lands at a seeded point in its first interval, so things built
  together don't fire together.
- A run that fails is undone; the timer runs again a whole interval later.
- A timer whose code waits runs it as a task; while the task waits, the timer's runs are
  skipped.
- A timer is named by its interval as written: a live edit of its body keeps its time;
  rewriting the interval makes a new timer.

```patina
component Beacon {
    let pulse_rate = 2/min
    var pulses = 0
    var ticks = 0

    on every 1 / pulse_rate {
        pulses += 1
    }

    on tick {
        ticks += 1
    }
}
```

`on start { … }` runs once for each entity, on its component's first tick: after the
entity is spawned, after the component is added, or after a live edit adds the
component or the handler. It doesn't run again when a save restores the entity. A start
that fails is undone and tried again a second later. It is given nothing; a block has
none, and neither has a client component.

```patina
component Turret {
    sync var armed = false

    on start {
        armed = true
    }
}
```

A block's timers also take a random form: `on every ~8min` (a chance on every tick
averaging that interval), `on every 1s, chance: 0.05`, and `on every 6min..10min`, and
may count in ticks (`on every 20t`) ([Components and data](components-and-data.md#blocks)).

## Time of day

`on dawn` and `on dusk` are heard by a world's components only (components listed as
world components in the experience's data).

## Settings changing

`on settings_changed(why: SettingsChange)` runs when a setting of a placed thing changed
while the game runs: `.edited` (tuned in the studio or the console), `.reset`,
`.new_default` (a release or a live edit gave a new default to a thing nobody tuned), or
`.cleared` (the placed thing a setting pointed at was destroyed). Code reads the new
values next time anyway; the handler is for work that follows from them. It isn't told
which settings changed.

## Requests

A player's screen and client code reach the server only through requests:
`on request name(player: Player, values…) { … }`. The engine fills in `player` with the
real sender, drops values of the wrong type, limits how often each player sends, and
delivers a request to an entity's component only within that entity's use range, or
while a screen the server opened on it is open for the sender. A request's sender with
no written type is a `Player`; a `string` a request carries is at most 256 bytes. A
request returns nothing: answers go back through `tell` or synced state. A `pub fn` is
never reachable from a screen.

Client code sends one with `requests.send(Shop.buy, count: 1)`: the request is named
written out, as its component (one of the mod's own) and the request's name; its values
go by their names, and `on:` is the entity it is about, the client component's own when
left out. A record of a kind of data isn't sent from client code yet (P0865). A request
whose values the handler can't read is dropped, and the mod's script log says so.

A request may carry a place or a thing: a `Vec3`, a `BlockPos` and an `Entity`. A
`Vec3` that isn't three finite numbers is dropped. An entity is found again on the
server in the sender's view; one the sender no longer sees is let go without a word,
and so is one that lacks what `with` asks (`target: Entity with Health`). None of them
may be `?` or have a default, and a screen sends none.

```patina
component Turret {
    var row = 0
    var shots = 0

    on request fire(player: Player, at: BlockPos, target: Entity) {
        if at.z < 0 || at.z > 15 { return }
        row = at.z
        shots += 1
    }
}
```

```patina
component Shop {
    let price = 5
    sync var sold = 0

    on request buy(player: Player, count: int) {
        if count < 1 || count > 10 { return }
        sold += count
        player.tell("Bought {count}.")
    }
}

client component ShopSign {
    var asked = false

    on frame {
        if asked {
            return
        }
        requests.send(Shop.buy, count: 1)
        asked = true
    }
}
```

## Input

Input actions are declared in data (key, kind, scope, default bindings) and named like
assets. `on press(@game:grapple)` and `on release(@game:grapple, held: time)` run on the
server, for components on the body of the player who pressed, a tick after the press;
`held` is how long the key was held.

`entity.input.held(@game:charge)` is whether the body's player holds an action this tick
(a press holds for its whole tick; an axis is held off its rest), and
`entity.input.value(@game:steer)` an axis's value, a `Vec3` with one axis in `x` and a
stick's two in `x` and `y` (each from -1 to 1 of a metre). Server code reads what the
server played for the body this tick: nothing for a body no player controls.
`player.input` is their body's. A button has no value (P0515).

A Local action (`scope: Local`: a zoom, a hotbar key) stays on the player's machine, so
only client code hears it (P0514).

### Predicted handlers

`predicted on press(…)`, `predicted on release(…)` and `predicted on entity.motion.ended`
also run on the presser's own machine on the same input tick, so the player sees the
result at once; if the server's answer differs, the presser's copy is undone. Predicted
code reads only what the player's machine has (its own body and aim, settings, synced
vars, loaded blocks) and changes only what the engine can predict and undo (its
component's synced vars, cooldowns, motions, cues and tags on its own body). Anything else
goes in `server { … }`, which the player's machine skips. Predicted code can't wait,
`random` in it is seeded from the press the same on both machines (inside `server { }`
it is the world's, as in server code), and maths (`sin`) is the engine's deterministic
version, the same bits on both. A run has one grant of fuel, the same on both machines;
on the server its `server { }` blocks spend from it too, so a block's heavy work goes in
a task it starts rather than in the block.

An entity's gameplay tags read like a list: `entity.tags.contains(@t)`,
`entity.tags.add(@t)` and `entity.tags.remove(@t)`. Predicted code reads and changes its
own body's tags, outside `server { }`, through the press, on both machines alike; the
press's reaction is the only way a script changes a tag (P0825 elsewhere, P0826 inside
`server { }`). Another entity's tags are read in `server { }` (P0845 outside it), and any
entity's in server code. Client code has none (P0854). A tag predicted code reads must reach the
presser's machine: declare it `Tag(id: "game:hidden", replicate: Owner)`. One declared for
the server alone reads as absent there, and the press is taken back.

```patina
component Cloak {
    sync var flips = 0

    predicted on press(@game:grapple) {
        if entity.tags.contains(@base:tag/opens_doors) {
            entity.tags.remove(@base:tag/opens_doors)
        } else {
            entity.tags.add(@base:tag/opens_doors)
        }
        flips += 1
    }
}
```

```patina
component Dash {
    let reach = 20m
    sync var dashes = 0

    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: reach, hits: .blocks) ?? return
        dashes += 1
        server {
            play_sound(@game:hook_thunk)
        }
    }
}
```

`entity.aim.trace(within:, hits:, shape:)` is the nearest thing along the press's aim:
`hits:` is `.blocks`, `.entities` or `.anything`, and `shape:` is `.ray` (when left out)
or `.sphere(r)`, a sphere of radius `r` swept along the ray, which meets what passes
within `r` of it (the engine holds `r` to 8 m). A `Hit` has its `point`, its `distance`
along the ray, the `entity` it hit (tested in predicted code, used in `server { }`), the
`normal` the surface it hit faces (a `Vec3` one long, out of the block's face or the
body's box), and the `block` it hit, a `BlockPos?` that is `none` for an entity. Both
machines read the normal and the block alike. `world.trace(from:, to:, hits:)` gives the
same `Hit?` along a segment, never rewound.

In a development session the studio compares each predicted run with the server's, and
when they differ it names the first effect that differs, with its line. Effects are
counted in the engine's order, not the source's. The synced vars the run changed come
first: component by component, in an order of the engine's own, and within a component
in the order its vars are declared, each once with its last value (a var changed and put
back counts for nothing). Then come cooldowns, motions, cues and tags, in the order the
code made them. So the effect named can be a line below the first line that did
something different.

```patina
component Staff {
    sync var casts = 0

    predicted on press(@game:cast) {
        if !entity.cooldown_ready("recharge") { return }
        let hit = entity.aim.trace(within: 20m, hits: .anything) ?? return
        entity.start_cooldown("recharge", for: 1s)
        casts += 1
        entity.play_cue(@base:frost_cast, at: hit.point)
    }
}
```

When the server's recharge is still running and the presser's machine doesn't know it
yet, the server's run returns at its first line and does nothing. The presser's run did
three things, and the studio names `casts += 1` as effect 0, though the cooldown started
a line above it.

### Client code

A `client component` runs on every machine that can see its entity, and changes only how
things look there: it draws for the frame in `on frame(dt: time)`, plays local sounds and
effects, and keeps vars of its own, which are never synced or saved. It reads its
settings, the synced vars and the settings of what it needs, `entity`, `dt`, `me` (the
player at this machine), `camera` (this machine's view: its `position`, `forward`, `up`,
`fov` and `mode`) and `pointer` (this machine's pointer), and asks the server with a
request.

- `entity.position` is where the entity is drawn this frame, as smooth as the picture
  is, not where the server last put it. An entity this machine doesn't draw (out of
  view, or with no model) has no place here: reading it ends that entity's frame, as
  reading `me` does before this machine has a body, and the other entities still run.
- It reads the synced vars and settings of its world's, realm's and experience's
  components (`world.Board.wave`, `realm.Questbook.chapter`, `experience.Ledger.season`),
  and of a component on an entity it holds (`tower.Part.reach`), as this machine has
  them. One this machine doesn't have (the entity is out of view or lacks the
  component, the world's state hasn't come yet, or a `sync(owner)` var is another
  player's) ends that entity's frame the same way. A var only the server has is
  P0856, and client code calls no other entity's function (P0854).

- It draws lines, rings, ropes, boxes (`draw.box(at:, size:)`, a box's edges centred on
  a place), markers (`draw.marker(at:)`, a small three-way cross at a place) and words
  (`draw.text("…", at:)`) in a colour (`.green`, `.rgb(255, 160, 0, alpha: 0.5)`; the
  rope's brass when none) and a width in screen pixels, on top of the world with
  `on_top: true`.
- `entity.play_cue(@sound, at:)` plays a sound on this machine only, and
  `entity.play_particles(@fx, at:)` a particle effect; `camera.shake(strength:, for:)`
  shakes this player's camera, scaled by their own setting.
- `play_cue` and `play_particles` give the `Cue` they played. A client component's var
  keeps one (`var hum: Cue? = none`), and `hum.stop()` (or `hum?.stop()`) stops it: a cue
  is the machine's that played it, so no server component's var keeps one (P0407) and
  server code stops none (P0860). A cue that never played (another mod's sound, past 32
  a frame) is `none`.
- `me.open_screen(@s)` and `me.close_screen(@s)` open and close a screen on this machine,
  about what this machine already has: the player, their world, realm or experience, or
  an entity `on:` one. A screen about an entity that shows a `sync(viewers)` var is
  refused (P0891): only the players the server opened a screen for have that var, so
  open it from server code. A dependency's screen is checked the same way: its
  surface marks its components' `sync(viewers)` vars. A screen about a team, or a block, is the server's to open.
- `now()` is real time on this machine: its own clock, the one its screens count down
  against, read at the call. A `Moment` the server set compares with it as long as the
  two clocks agree; an engine that answers real time on the server only refuses it in
  client code (P0854).
- It hears this machine's own presses: `on press(@game:zoom)` and `on release(@game:zoom)`
  run once per input tick on the player's own body, Local actions and Simulation ones
  alike, and are given nothing (P0517) and never predicted (P0516). Like a `sync` event's
  handler, a press handler can't draw: it sets a var `on frame` draws.
- `me.input.held(@a)` and `me.input.value(@a)` read this machine's own input this tick;
  another player's input reads nothing held.
- `me.input.enter(@game:placing)` switches this machine's input to one of the mod's
  input contexts, a set of its actions with a cursor of its own that its
  `data/declarations/contexts.ron` declares (the key is checked against it, as an
  action's is). Its actions and cursor take hold from the next frame.
  `me.input.leave(@game:placing)` switches it off (nothing when it isn't on), and
  `me.input.in(@game:placing)` is whether it is on and not suspended under another. The
  data says what a context holds; code only switches it. When the engine refuses an
  `enter` (no mod declares the context, it is another mod's, or it is a base context),
  the reason is a problem in this machine's script log with the line, and the handler
  ends there, as at a fault.
- `camera.set_mode(.top_down)` asks for a camera mode (`.first_person` gives the camera
  back, `.spectator` and `.top_down` take it); `camera.move_to(place, yaw: 90deg,
  pitch: -30deg, fov: 70deg, over: 0.5s)` jumps or blends the detached camera to a pose
  (yaw 0deg looks north and positive turns left, so 90deg looks west; `yaw`, `pitch`,
  `fov` and `over` may be left out, and a `yaw` or `pitch` left out keeps the camera's
  own); `camera.set_fly_speed(20m/s)` sets the spectator camera's speed.
  The engine takes them from the mod whose exclusive input context holds the input, or
  from any mod when none does; a refusal is a problem in the script log with the
  engine's reason, and the handler ends there.
- `me.rumble(low:, high:, for:)` rumbles this machine's gamepad (each motor 0 to 1): no
  machine rumbles yet, so it does nothing for now.
- `me.would_use` is what the crosshair would use now, or `none`: its `prompt` (a
  `string`, as the game's data wrote it), its `action` (an `Action`), whether it
  `needs_hold`, and a hold's progress, `hold` (a `float?` from 0 to 1). It drives a
  prompt on the HUD; the server decides the use.

```patina
client component Prompt {
    var words = ""
    var progress = 0.0
    on frame {
        if let use = me.would_use {
            words = use.prompt
            progress = use.hold ?? 0.0
        } else {
            words = ""
        }
    }
}
```

- `me.device` is the device prompts show, a `Device` (`.keyboard_and_mouse`, `.gamepad`,
  `.touch`), and `me.gamepad` the pad's family (`.xbox`, `.playstation`, `.switch_pro`,
  `.joycon_pair`, `.joycon`, `.gamecube`, `.steam_controller`, `.steam_deck`, `.other`),
  `none` while no pad is connected: what a HUD needs to show the right button pictures.
  `on device_changed(to: Device)` is heard once, on the frame the device changes (never
  on the first frame), before that frame's `on frame`.
- A HUD layer or a screen on this machine binds its vars as it binds synced ones:
  `Bind("me/game:scope.zooms")`.
- `pointer` is where this machine points this tick. `pointer.free` is whether the cursor
  is free (not grabbed for looking around) and `pointer.over_view` whether it is over the
  game's view, not a menu or a panel. `pointer.origin` and `pointer.direction` are the
  ray through the cursor, or through the screen's centre while the cursor is grabbed: a
  place and a direction one long. `pointer.block` is the `BlockPos?` of the block under
  the ray and `pointer.face` the `Vec3?` its face there faces, out of the block; both are
  `none` when the ray meets no block. `pointer.on_ground(at: 64m)` is the `Vec3?` where
  the ray crosses the level plane at that height: `none` when the ray is level or points
  away from the plane.
- `camera.trace(toward: camera.forward, within: 60m)` is the nearest thing along a ray
  from the camera's eye, as this machine has the world: a `Hit?` like a server trace's,
  its `point`, `distance` and `entity` (`hits: .blocks` leaves entities out). Its
  `normal` and `block` are the server's: reading either in client code is P0854.
  `pointer.entity(within: 100m)` is the `Entity?` under the pointer, `none` when a block
  is nearer: `pointer.entity(within: 100m) == entity` is whether the pointer is on this
  entity. A hit's entity is the same kind of value as `entity`, and this machine's own
  body is never hit. Each is one call to the engine: cast once a frame and keep the
  hit.
- Of what it needs it reads the `sync` vars, which every machine that sees the entity
  has, and the `sync(owner)` vars, which only the owner's machine has. On any other
  machine a read of a `sync(owner)` var ends that entity's frame, or that handler:
  nothing it drew in that frame is shown, its vars stay as they were, and it is no
  problem in the script log. Code that should do something on every machine leaves
  before the read: `if entity != me { return }`. A plain `var` is the server's (P0856).
- It calls its own functions, and a function that only computes: a struct's function, or
  one added to a type with `extend`, that reads nothing but its parameters and `self`,
  gives back a value and does nothing else, and calls only functions like it. Server
  code calls the same function, so a rule is written once and the server's check and
  the player's preview can't drift apart. A function that reads a component's var or
  setting, asks the world anything, or changes anything is refused at the call
  (P0854), and its help names the first such thing. A needed component's functions
  are the server's, whatever they do. (This is narrower than the "computes only" of a
  brain's score, which may read the world.)
- Each of these in server code is an error: drawing, this machine's effects, stopping
  a cue, switching an input context, a rumble, `would_use`, `device` and `gamepad` P0860,
  `me`, `camera` and `pointer` P0859, and `on device_changed` in a server component
  P0852.

```patina
component Wallet {
    sync(owner) var picked = ""
}

client component Builder {
    needs wallet: Wallet

    on frame {
        if entity != me { return }
        if wallet.picked == "" { return }
        draw.ring(at: entity.socket(@base:hand_r), normal: .up, radius: 1m)
    }
}
```

```patina
component Plot {
    sync var marked = 0
}

client component PlotCursor {
    needs plot: Plot

    on frame {
        if pointer.free && pointer.over_view {
            if let spot = pointer.on_ground(at: 64m) {
                draw.ring(at: spot, normal: .up, radius: 0.5m)
            }
        }
    }
}
```

```patina
component Book {
    sync var opens = 0
}

client component BookHud {
    needs book: Book

    on frame {
        if entity != me {
            return
        }
        let hand = entity.socket(@base:hand_r)
        draw.line(from: hand, to: hand + 1m * .up, colour: .green, width: 3.0)
        draw.text("opened {book.opens}", at: hand, colour: .yellow, on_top: true)
    }
}
```

One test of a spot, asked by the server before it builds and by the player's machine
to colour the cursor:

```patina
extend Vec3 {
    fn on_road() -> bool => self.x > -14m && self.x < 10m && self.z > -9m && self.z < -7m
}

component Builder {
    sync var placed = 0

    on request place(player: Player, x: float, z: float) {
        let spot = x * .east + 64.0 * .up + z * .south
        if spot.on_road() {
            player.tell("Not on the road.")
            return
        }
        placed += 1
    }
}

client component BuildCursor {
    needs builder: Builder

    on frame {
        if let spot = pointer.on_ground(at: 64m) {
            if spot.on_road() {
                draw.ring(at: spot, normal: .up, radius: 0.5m, colour: .red)
            } else {
                draw.ring(at: spot, normal: .up, radius: 0.5m, colour: .green)
            }
        }
    }
}
```

A press client code hears, and a key it reads held, both this machine's own:

```patina mod=scope file=scripts/scope.pta
component Rifle {
    sync var steady = false
}

client component Scope {
    needs rifle: Rifle
    var zooms = 0
    var zoomed_for = 0s

    on press(@game:zoom) {
        zooms += 1
    }

    on frame(dt: time) {
        if entity != me {
            return
        }
        if me.input.held(@game:zoom) {
            zoomed_for += dt
        }
    }
}
```

```ron mod=scope file=data/declarations/actions.ron
[(key: "game:zoom", kind: Button, scope: Local)]
```

A hum played while a synced var says so, kept, and stopped when it stops saying so:

```patina
component Cloak {
    sync var hidden = false
}

client component Hum {
    needs cloak: Cloak
    var hum: Cue? = none

    on frame {
        if let h = hum {
            if !cloak.hidden {
                h.stop()
                hum = none
            }
        } else if cloak.hidden {
            hum = entity.play_cue(@base:door_creak, at: entity.socket(@base:hand_r))
        }
    }
}
```

## Synced and public events

`sync event x` and `sync(owner) event x` also reach players' machines, where a client
component hears them; they carry plain values only (no entity or player), and a client
handler of one can't draw. `pub event x` reaches handlers in other mods that depend on
this one ([Mods and dependencies](mods.md)).
