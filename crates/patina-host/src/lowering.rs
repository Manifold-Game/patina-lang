//! The lowering section of a host's surface profile (`"lowering"` in `surface`): what
//! the compiled code does for some of the host's members beyond calling them.
//!
//! A host member is a call into the host by default: lowering flattens its arguments
//! and emits a host call, which the host's backend binds. Some members need more of
//! the compiler, and the host says which, by the member's target:
//!
//! ```json
//! "lowering": {
//!   "members": {
//!     "toy:spot.x":       { "inline": { "axis": 0 } },
//!     "toy:spot.up":      { "inline": { "step": [0, 1, 0] } },
//!     "toy:here":         { "carrier": true },
//!     "toy:camera.move":  { "sited": true },
//!     "toy:draw.line":    { "anchors": [0, 1] },
//!     "toy:actor.socket": { "anchor": true },
//!     "toy:world.paint":  { "job": "toy.paint.start", "done": "toy.paint.done",
//!                           "event": "World.painted" },
//!     "toy:dial.drag":    { "setting_arg": "sets" },
//!     "toy:stage":        { "steady": true },
//!     "toy:stage.make":   { "makes_carrier": true },
//!     "toy:draw.words":   { "label": true },
//!     "toy:model.part":   { "part": true },
//!     "toy:draw.flash":   { "acts_at_place": true, "local_gives": "Flash" }
//!   },
//!   "tool": { "value": "Tile", "index": "Stamp", "named": "toy.stamp.named",
//!             "random": "toy.stamp.random" }
//! }
//! ```
//!
//! Every entry is optional, and a host with no section has members that are only
//! calls. The core gives each flag its meaning ([`MemberLowering`]); the targets are
//! the host's. The section is data, not a backend hook, so the front end that checks
//! and lowers a script with no backend (`patina-interp`'s) lowers the host's members
//! as a build does.

use std::collections::BTreeMap;

use serde_json::Value as Json;

/// The lowering section: the members that need more than a call, by target, and the
/// host types a tool's code reads as values of the stroke.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoweringSurface {
    /// What the compiled code does for each member that needs more than a call, by
    /// the member's target.
    pub members: BTreeMap<String, MemberLowering>,
    /// The host types a tool kind's code reads as the stroke's own values
    /// ([`ToolTypes`]); none for a host without tools.
    pub tool: ToolTypes,
}

/// What lowering does for one host member, beyond a call. Each field is a flag the
/// core reads; a member usually has one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MemberLowering {
    /// The compiled code works the member out itself, with no call: a place's axis,
    /// a step, a direction, an area's cells ([`Inline`]).
    pub inline: Option<Inline>,
    /// The call is handed the run's carrier (its handle) after its arguments: the
    /// member answers for the code's own carrier (`"carrier": true`; Manifold's
    /// `world` and `realm`).
    pub carrier: bool,
    /// The host may refuse the call, and a refusal ends the run with the host's
    /// reason in the log, as a fault does: the call is handed its site and the run's
    /// carrier's lasting id after its arguments (`"sited": true`).
    pub sited: bool,
    /// The arguments (by index) that are places the host may anchor to something it
    /// draws (`"anchors": [0, 1]`): each is passed as an anchor of seven values,
    /// whether it is an [`MemberLowering::anchor`] call or a place, the place, and
    /// the anchor's carrier and key name.
    pub anchors: Vec<usize>,
    /// A call of this member written in an anchored argument is an anchor the host
    /// finds when it draws (`"anchor": true`; Manifold's `entity.socket(@k)`), not
    /// a place worked out now.
    pub anchor: bool,
    /// A job the code waits for (`"job": "<glue>"`): the backend's function that
    /// starts it, which the waiting code calls with the arguments
    /// ([`MemberLowering::job_receiver`]: the receiver's values first).
    pub job: Option<String>,
    /// The job's call takes its receiver's values before its arguments
    /// (`"receiver": true`).
    pub job_receiver: bool,
    /// A job's reader of its end (`"done": "<glue>"`): given the bytes of the event
    /// that woke the waiting call, it gives the wait's status, what the job gives and
    /// what its failure carries. A job has one.
    pub job_done: Option<String>,
    /// The host event a job's end wakes its waiting call with (`"event":
    /// "<Type>.<event>"`). A job has one.
    pub job_event: Option<String>,
    /// The label of an argument that names one of the unit's settings, passed as
    /// the setting's index rather than its value (`"setting_arg": "sets"`).
    pub setting_arg: Option<String>,
    /// What it reads holds still for a run: a run sees it as it was when the run
    /// began (`"steady": true`; Manifold's `world`). A loop whose condition reads
    /// only such values and its own locals can never end inside the run (P0890).
    pub steady: bool,
    /// The call makes a carrier from the prefab it is given first, and what it makes
    /// carries what the prefab's `with` says (`"makes_carrier": true`; Manifold's
    /// `world.spawn`): the checker follows a made carrier's name through the code.
    pub makes_carrier: bool,
    /// It draws words in the world (`"label": true`; Manifold's `draw.text`): on a
    /// host whose text is per reader, words written at the call are checked as a
    /// string, drawn in the mod's own language.
    pub label: bool,
    /// It names a part of a carrier's model by fixed text (`"part": true`;
    /// Manifold's `entity.model.part`): a setting may hold one, read when the
    /// setting is.
    pub part: bool,
    /// It acts at a place it is given and reads nothing of the carrier it is called
    /// on (`"acts_at_place": true`; Manifold's `play_cue(@k, at: p)`): written bare
    /// in code that has no carrier (a per-handle unit's, a glue on one), it is still
    /// a call, on the run's own carrier.
    pub acts_at_place: bool,
    /// What the call gives in code of a local side (`"local_gives": "Cue"`): it acts
    /// on that machine alone and gives a value of this host type, the handle of what
    /// it did there (Manifold's `play_cue` gives the `Cue` that `stop` ends).
    /// Anywhere else it gives what the member declares. A `let` that keeps the call
    /// where it gives nothing says so.
    pub local_gives: Option<String>,
    /// Code calls it by its bare name, on the host's world (`"bare": true`;
    /// Manifold's `now()` and `random_offset(within: 2)`, members of `world`): the
    /// global whose role is [`crate::roles::GlobalRole::World`].
    pub bare: bool,
}

/// What the compiled code works out itself for an inline member
/// ([`MemberLowering::inline`]). Places and directions are three numbers; an area is
/// the prelude's enum of a box, a sphere and a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Inline {
    /// Carried as nothing: nothing to work out (`"nothing"`).
    Nothing,
    /// One axis of a place (`{ "axis": 0 }`).
    Axis(usize),
    /// The place one step away (`{ "step": [0, 1, 0] }`).
    Step([i64; 3]),
    /// An offset drawn on each axis from `-n` to `n` (`"random_offset"`).
    RandomOffset,
    /// A direction one unit long (`{ "direction": [0, 0, -1] }`).
    Direction([i8; 3]),
    /// Whether an area holds a place (`"area_contains"`).
    AreaContains,
    /// Every cell an area holds, up to a limit (`"area_cells"`).
    AreaCells,
    /// The smallest box that holds an area, its smaller corner first
    /// (`"area_bounds"`).
    AreaBounds,
    /// The cell a place is in: each number rounded down (`"floor_cell"`).
    FloorCell,
    /// The place at a cell's centre (`"cell_centre"`).
    CellCentre,
}

/// The host types a tool kind's code reads as values of the stroke it runs for
/// (Manifold's brushes): a value of [`ToolTypes::value`] is its value and its type,
/// and two are the same when their types are; a value of [`ToolTypes::index`] is
/// its number in the stroke.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ToolTypes {
    /// The host type a tool's code reads as a value and its type (`"value"`).
    pub value: Option<String>,
    /// The host type a tool's code reads as a number in the stroke (`"index"`).
    pub index: Option<String>,
    /// The backend's entry that gives a value a tool's code names, as its value and
    /// its type, through the stroke's table (`"named"`).
    pub named: Option<String>,
    /// The backend's entry a tool's code draws from (`random(in:)`): the same on
    /// every machine, from the stroke's seed and the place (`"random"`).
    pub random: Option<String>,
}

impl LoweringSurface {
    /// What lowering does for the member bound to `target`, if anything beyond a
    /// call.
    pub fn member(&self, target: &str) -> Option<&MemberLowering> {
        self.members.get(target)
    }

    /// What the compiled code works out for the member bound to `target`, when it
    /// works it out itself.
    pub fn inline(&self, target: &str) -> Option<Inline> {
        self.member(target)?.inline
    }

    /// Read the section's JSON.
    pub(crate) fn from_json(j: &Json) -> Result<LoweringSurface, String> {
        let mut out = LoweringSurface::default();
        match j.get("members") {
            None | Some(Json::Null) => {}
            Some(Json::Object(m)) => {
                for (target, v) in m {
                    out.members.insert(target.clone(), member(target, v)?);
                }
            }
            Some(_) => return Err("surface: `lowering`: `members` is not an object".into()),
        }
        if let Some(t) = j.get("tool").filter(|t| !t.is_null()) {
            let name = |key: &str| t.get(key).and_then(Json::as_str).map(str::to_string);
            out.tool = ToolTypes {
                value: name("value"),
                index: name("index"),
                named: name("named"),
                random: name("random"),
            };
        }
        Ok(out)
    }
}

/// One member's entry.
fn member(target: &str, v: &Json) -> Result<MemberLowering, String> {
    let flag = |key: &str| v.get(key).and_then(Json::as_bool).unwrap_or(false);
    let text = |key: &str| v.get(key).and_then(Json::as_str).map(str::to_string);
    let anchors = match v.get("anchors") {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::Array(a)) => a
            .iter()
            .map(|i| {
                i.as_u64().map(|i| i as usize).ok_or_else(|| {
                    format!("surface: `lowering`: `{target}`'s anchors are argument indices")
                })
            })
            .collect::<Result<_, _>>()?,
        Some(_) => {
            return Err(format!(
                "surface: `lowering`: `{target}`'s anchors are a list"
            ));
        }
    };
    Ok(MemberLowering {
        inline: v.get("inline").map(|i| inline(target, i)).transpose()?,
        carrier: flag("carrier"),
        sited: flag("sited"),
        anchors,
        anchor: flag("anchor"),
        job: text("job"),
        job_receiver: flag("receiver"),
        job_done: text("done"),
        job_event: text("event"),
        setting_arg: text("setting_arg"),
        steady: flag("steady"),
        makes_carrier: flag("makes_carrier"),
        label: flag("label"),
        part: flag("part"),
        acts_at_place: flag("acts_at_place"),
        local_gives: text("local_gives"),
        bare: flag("bare"),
    })
    .and_then(|m| {
        if m.job.is_some() != (m.job_done.is_some() && m.job_event.is_some()) {
            return Err(format!(
                "surface: `lowering`: `{target}`: a `job` goes with its `done` and its `event`"
            ));
        }
        Ok(m)
    })
}

/// An inline member's computation: a word, or an object of one key.
fn inline(target: &str, v: &Json) -> Result<Inline, String> {
    let bad = || {
        format!("surface: `lowering`: `{target}`'s `inline` is no computation the core knows: {v}")
    };
    if let Some(word) = v.as_str() {
        return Ok(match word {
            "nothing" => Inline::Nothing,
            "random_offset" => Inline::RandomOffset,
            "area_contains" => Inline::AreaContains,
            "area_cells" => Inline::AreaCells,
            "area_bounds" => Inline::AreaBounds,
            "floor_cell" => Inline::FloorCell,
            "cell_centre" => Inline::CellCentre,
            _ => return Err(bad()),
        });
    }
    let three = |key: &str| -> Option<[i64; 3]> {
        let a = v.get(key)?.as_array()?;
        match a.as_slice() {
            [x, y, z] => Some([x.as_i64()?, y.as_i64()?, z.as_i64()?]),
            _ => None,
        }
    };
    if let Some(axis) = v.get("axis").and_then(Json::as_u64).filter(|a| *a < 3) {
        Ok(Inline::Axis(axis as usize))
    } else if let Some(step) = three("step") {
        Ok(Inline::Step(step))
    } else if let Some(d) = three("direction").filter(|d| d.iter().all(|x| (-1..=1).contains(x))) {
        Ok(Inline::Direction(d.map(|x| x as i8)))
    } else {
        Err(bad())
    }
}

#[cfg(test)]
#[path = "../tests/src/lowering_test.rs"]
mod tests;
