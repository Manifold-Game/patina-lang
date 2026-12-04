# Proposal: a motion's step sees the player's input (revises P4)

**Status: decided and built (2026-12-01).** The owner accepted the recommendations below
("Yes, build it"): the proposed names, an `acceleration` unit, and held actions deferred
with the shape in open question 3. `docs/decisions.md` records it beside P4.

## What changes

P4 (`docs/decisions.md`, "Motions [P4]") gives a motion's `step` a `Body` (position,
velocity, on the ground) and a `StepInput` (the step's length, how many steps ran, and,
since base-lib-1 E1, the body's gravity). While a motion runs it replaces the body's own
movement, so the player has no say in it: a grapple can't be steered in the air, and a
glider, a jetpack, a wall-run or a climb can't be written as a motion at all.

The proposal adds the player's input to `StepInput`:

```
// What one movement step knows: how long it is, how many steps the motion has run
// before it, the body's gravity, and what the player is doing.
struct StepInput {
    dt: time
    step: int
    gravity: float        // metres a second squared, downward
    move: Vec3            // where the movement keys point, in the world: flat, length 0 to 1
    look: Vec3            // the way the body looks, length 1
    rise: float           // the up and down keys (flying, swimming), -1 to 1
    jumped: bool          // jump was pressed this step
    jumping: bool         // jump is held
    sprinting: bool
    sneaking: bool
}
```

- `move` is the keys turned by the body's yaw, the same turn walking uses: a step
  answering `.keep(input.move * 6m/s)` moves the way walking at 6 m/s would.
- A body with no player (a creature) has a zero `move`, zero `rise` and no buttons; its
  `look` is still where it looks. A downed or dead body has no movement input either.
- The engine computes `move` and `look` deterministically on both machines, so a step
  that reads them predicts as any other step does. Nothing in the language changes
  about where a step runs or what else it may read.

## Example: a grapple you can steer

The play kit's swinging grapple (rung 14) with air control: the keys add a little
velocity across the rope each step.

```
struct Swing: Motion {
    anchor: Vec3
    reel: speed
    shortest: distance
    fastest: speed
    steer: speed          // how much velocity the keys add each second

    fn step(body: Body, input: StepInput) -> Step {
        let up: Vec3 = .up
        var v = body.velocity - up * (input.gravity * input.dt)
        v = v + input.move * (steer * input.dt * (1.0 / 1s))   // a sketch: see the open question
        // ...the rope as before: never away from the hook, reeling in at `reel`...
        return .keep(v)
    }
}
```

## What it needs

- **The engine** sends the fields: spec
  `docs/superpowers/specs/2026-12-01-motion-step-input-design.md` in the engine
  repository (branch `spec/motion-step-input`). It also fixes `move_axis`, which today
  carries right and up instead of right and forward; nothing reads it yet.
- **The compiler:**
  - The prelude's `StepInput` gains the fields above.
  - `patina-manifold/src/motion.rs` decodes the engine's appended fields instead of
    skipping them.
  - A step that reads one, built against an engine whose surface lacks
    `motion_step_input`, is refused with a new diagnostic. It names the engine version
    that has it.
- **Tests:**
  - A sema test for the fields' types.
  - A `patina-db` test decoding a step call with the new fields.
  - An end-to-end test on a real server in which a predicted motion answering
    `input.move * speed` moves the body where the keys point, with no correction.
- **Docs:**
  - `docs/reference` describes `StepInput`.
  - `docs/decisions.md` records the revision beside P4.

## Open questions for the owner

1. **The names.** Proposed: `move`, `look`, `rise`, `jumped`, `jumping`, `sprinting`,
   `sneaking`. `move` and `look` match the player's words. The alternative is the
   engine's (`wish`, `aim`, `move_up`, `jump`, `jump_held`, `sprint`, `sneak`).
   Recommendation: the proposed names; the engine's stay on its side.
2. **Units for an acceleration.** The example needs "speed per second". P4's motions
   avoided it (`input.gravity` is a bare `float`). Options:
   - (a) an `acceleration` unit (`10m/s/s`);
   - (b) `speed * input.dt` read as "this step's share", with `steer` meaning
     metres a second gained per second;
   - (c) leave it to floats.

   Recommendation: (a). Gravity would become one too, but changing `input.gravity`'s
   type breaks every motion that reads it, so it needs its own migration note.
3. **Held actions (`input.held(@game:dive)`).** This is not in this proposal. The engine
   spec's recommendation is a later change in which a motion names up to four actions
   when it starts. The language shape would be `start(m, until:, reads: [@game:dive])`
   and `input.held(@game:dive)`. Recommendation: decide the shape now, and build it after
   this.
4. **The base library's motions.** Should `Tether` steer, and should base gain a
   `Glide`? Recommendation: base-player's call after this lands. That is base content,
   not language.
   **Decided by the owner, 2026-12-04:** `Tether` does not respond to the movement keys,
   and base-player gains `Glide` (built; its shape in `docs/decisions.md`).
