# Editor code

Editor code is the mod's own tools for building worlds: `brush Name { … }` paints the world
and `gizmo for Component { … }` draws handles on placed things. It ships in the mod's one
component but runs only in the studio and the in-game editor, never in a player's game,
and only for players with the editor permission.

## Brushes

A brush's settings are its **tool options**, as a component's are inspector fields: the
type picks the control, a range type (`0.0..0.2`, `1..8`, `1m..30m`) gives a slider that
keeps the value inside, `step` adds notches the value snaps to, and the comment at the end
of the line is the tooltip. An angle option shows in degrees and is radians in the code.

### Strokes

`on stroke(area: BrushArea)` gets everything a stroke covered. Its code runs while the
player hovers, for the preview, and once more on release; `random` is seeded by the
stroke, so the preview is the result.

- `area.scatter(density:, spacing:)` gives places spread over the area, about `density`
  to a square metre and none closer than `spacing`; `area.cells` every cell;
  `area.contains(pos)` whether it covered one.
- `world.surface_at(place)` is the ground in a column of the stroke (`none` outside it):
  its top block, its cell and its slope. Reads through `world` see the world before the
  stroke.
- The stroke's changes go through `edit`: `edit.set(pos, block)`, `edit.clear(pos)`,
  `edit.place(blueprint, at:, turns:)`, and `edit.get(pos)` for the stroke so far.
- A stroke commits on release as one change and one undo step, in a single
  write-if-unchanged transaction; protections and the change log apply.
- `random(from: list)` gives an item and fails the stroke on an empty list. A failed
  stroke, or one over its budget, is refused with its line, and writes nothing.

```patina
brush ScatterTrees {
    let trees: [Blueprint] = [@game:oak_small, @game:oak_tall]
    let density: 0.0..0.2 = 0.02     // trees per square metre
    let spacing = 4m
    let max_slope = 30deg

    on stroke(area: BrushArea) {
        for spot in area.scatter(density: density, spacing: spacing) {
            let ground = world.surface_at(spot) ?? continue
            if ground.slope > max_slope { continue }
            if ground.block.has_trait(@base:liquid) { continue }
            let tree = random(from: trees)
            edit.place(tree, at: ground.position, turns: random(in: 0..3))
        }
    }
}
```

### Cell brushes

A brush with `fn cell(at: BlockPos, now: Block) -> Block?` answers for one position at a
time what it becomes, or `none` to leave it. It computes only and reads the world before
the stroke, so the studio runs it on many cells at once. List indexing (`bands[i]`) is
built in brush code.

```patina
brush Strata {
    let bands: [Block] = [@base:stone, @base:sandstone, @base:red_sandstone]
    let thickness: 1..8 = 3

    fn cell(at: BlockPos, now: Block) -> Block? {
        if now == @manifold:air { return none }
        return bands[(at.y div thickness) % bands.count]
    }
}
```

A cell brush may have its own mask, `fn mask(at: BlockPos, now: Block) -> bool`, which
narrows where it paints: for each position the editor asks the mask first, with what
`cell` is given, and calls `cell` only where the mask gives `true`. A mask follows
`cell`'s rules: it reads `at` and `now` only and changes nothing. It draws `random` from a
stream of its own, so adding one doesn't change what `cell` draws. The player's tool mask
applies before the brush sees a position, so both hold where it paints. An `on stroke`
brush decides where it writes in its own code and has no mask (P0953), and a brush of
only a mask is refused too (P0953): Enki's own masks aren't written in Patina yet.

```patina
brush Glaze {
    fn cell(at: BlockPos, now: Block) -> Block? {
        return @base:glass
    }

    // Only sandstone turns to glass.
    fn mask(at: BlockPos, now: Block) -> bool {
        return now == @base:sandstone
    }
}
```

In brush code a `Block` is the host's value: `now` keeps its state, `==` compares types,
and writing a named block writes its default state. **Not built yet:** a mask for the
editor's tool masks (they are still Enki's own scripts), and running brushes in the
browser.

## Gizmos

`gizmo for Component { … }` shows on every entity with that component in the editor.
`on draw(selected: bool)` runs each editor tick, and draws:

- `handle.arc(around:, axis:, from:, to:, radius:)` is a handle; `.drag(sets: setting,
  snap:)` ties it to an angle setting of the component, so dragging it is typing in the
  inspector (undoable, saved, live in a development session). `snap: 0` snaps to the
  setting's step, or not at all. An arc's angles are in the entity's frame: 0 is its
  facing about the axis, so an arc follows a thing placed turned.
- `handle.arrow(from:, along:, length:)` is an arrow from a place along a direction,
  `length` long; `.drag(sets: setting, snap:)` ties it to a distance setting, which
  dragging its tip along the direction sets.
- `handle.point(at:)` is a point at a place; `.drag(sets: setting, snap:)` ties it to a
  place setting (a `Vec3`), which dragging it sets, each axis snapping to `snap`.
- `handle.box(at:, size:)` is a box of a size centred on a place; `.drag(sets: setting,
  snap:)` ties it to a place setting holding its size, which dragging a face sets (the
  opposite face moves with it, so the box stays centred).
- `draw.label(text, at:)` puts words in the world for the frame.

A gizmo reads its component's settings, never its vars (the running game's state isn't
on the editor's machine), and not a setting that names an asset. A handle is tied where
it is drawn. Each drawing is worked out from what the editor hands it that tick, a
handle being dragged at its dragged value. Nothing calls a gizmo yet: gizmos wait for
the studio that will host them. The game never runs one.

```patina
component Hinge {
    let pivot = entity.model.part("hinge")
    let open_angle = 90deg
    var open = false

    pub fn toggle() {
        open = !open
    }
}

gizmo for Hinge {
    on draw(selected: bool) {
        let at = pivot.position
        handle.arc(around: at, axis: .up, from: 0deg, to: open_angle, radius: 1m)
            .drag(sets: open_angle, snap: 15deg)
        if selected {
            draw.label("{open_angle}", at: at + 1.2m * .up)
        }
    }
}
```

An arrow sets a distance: here a lamp's reach, dragged down from its bulb in half
metres, the setting's step.

```patina
component Lamp {
    let bulb = entity.model.part("bulb")
    let reach: 1m..10m step 0.5m = 4m   // how far down its light reaches
}

gizmo for Lamp {
    on draw(selected: bool) {
        handle.arrow(from: bulb.position, along: .down, length: reach)
            .drag(sets: reach, snap: 0)
    }
}
```

A point and a box set places. A place setting is written `Vec3(x:, y:, z:)`, each axis a
distance from the entity in its own frame (x east, y up and z south of the entity as it
was placed, turned with it), so a point and a box are drawn in the entity's frame too:
the editor places them by where the entity stands and how it faces.

```patina
component Spawner {
    let spawn_at = Vec3(x: 0m, y: 1m, z: 2m)   // where a wave appears
    let area = Vec3(x: 6m, y: 3m, z: 6m)       // the box a wave fills
}

gizmo for Spawner {
    on draw(selected: bool) {
        handle.point(at: spawn_at).drag(sets: spawn_at, snap: 0.5m)
        handle.box(at: spawn_at, size: area).drag(sets: area, snap: 1m)
    }
}
```
