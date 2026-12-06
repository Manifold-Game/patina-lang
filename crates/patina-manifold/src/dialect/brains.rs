//! Creatures [H2]: a mod's brain files checked against its scripts, both ways. Each
//! `Script("…")` a brain file writes names something of the shape its place needs
//! (a consideration's input a score, a target a setting, `var` or function giving an
//! entity or a place, a condition a function giving `bool`, a task a function giving
//! `Outcome`, an impulse an event), and each component learns its brains and hooks.
//! A setting or `var` a brain names as a target gets a function the compiler makes
//! ([`target_getters`]).

use patina_sema::brains::*;
use patina_sema::diag::Diagnostic;
use patina_sema::interface::DepFn;
use patina_sema::items::{Assets, ComponentSig, a_type, closest, type_name};
use patina_sema::prelude::HostPrelude;
use patina_sema::ty::{Repr, Ty};

/// Whether archetype `archetype` carries the component keyed `key` (`game:crow`),
/// or, with no key known, one named `snake` in any namespace.
fn carries(assets: &Assets, archetype: &str, key: Option<&str>, snake: &str) -> bool {
    assets
        .iter()
        .filter(|(_, k)| *k == "archetype_component")
        .filter_map(|(v, _)| v.split_once('#'))
        .filter(|(owner, _)| *owner == archetype)
        .any(|(_, c)| match key {
            Some(key) => c == key,
            None => c.split_once(':').is_some_and(|(_, n)| n == snake),
        })
}

/// One `Script("…")`, with what its file says around it.
struct Place<'a> {
    slot: &'a Slot,
    file: &'a str,
    /// The brains it serves: its own, or those whose activities run its tree.
    brains: Vec<String>,
    candidate: Candidate,
    /// It is an activity's `targets`: it gives the candidates, entities only.
    gives_candidates: bool,
    /// The archetypes that run it, each with the brain it runs it through: the
    /// brain it is written in, or one that extends it. Each must carry what it
    /// names [H2].
    runs: Vec<(String, String)>,
}

/// What an activity's hooks are given: the activity's target, from where its
/// candidates come, in the brain as merged with its parents.
fn candidate_of_merged(b: &MergedBrain<'_>, a: &ActivityDef) -> Candidate {
    match &a.targets {
        TargetSource::None => Candidate::None,
        TargetSource::Memory(k) if b.drop_memories.contains(k) => Candidate::Drop,
        _ => Candidate::Entity,
    }
}

/// A name a brain file writes stands on component `component` of whichever creature
/// runs it: each archetype that runs the brain, directly or through a brain that
/// extends it, must carry that component. An error at the name for each one that
/// doesn't, naming it (P0628) [H2; shared and parent brains checked per creature].
fn on_each_creature(
    place: &Place<'_>,
    prelude: &HostPrelude,
    assets: &Assets,
    component: &str,
    out: &mut Vec<(String, Diagnostic)>,
) {
    let key = prelude.component_keys.get(component).map(String::as_str);
    let snake = patina_sema::items::snake(component.rsplit('.').next().unwrap_or(component));
    let written = place.slot.name.as_str();
    let own = place.brains.first().map(String::as_str);
    for (archetype, brain) in &place.runs {
        if carries(assets, archetype, key, &snake) {
            continue;
        }
        let through = if place.slot.field.is_empty() {
            format!("`{brain}`, whose activity runs this state tree,")
        } else if Some(brain.as_str()) == own {
            "this brain".to_string()
        } else {
            format!("`{brain}`, which extends this brain,")
        };
        let what = key.map_or_else(
            || format!("`{component}`"),
            |k| format!("`{component}` (`{k}`)"),
        );
        out.push((
            place.file.to_string(),
            Diagnostic::error(
                "P0628",
                place.slot.range,
                format!(
                    "`{archetype}` runs {through} and doesn't carry `{component}`, which `{written}` is on"
                ),
            )
            .help(format!(
                "add {what} to `{archetype}`'s components, or name something a component it carries has"
            ))
            .in_file(place.file),
        ));
    }
}

/// Two activities run one tree: what both give.
fn merge(a: Candidate, b: Candidate) -> Candidate {
    match (a, b) {
        (x, y) if x == y => x,
        (Candidate::None, _) | (_, Candidate::None) => Candidate::None,
        _ => Candidate::Entity,
    }
}

/// How a place is named in a message, and what it needs.
fn place_words(shape: SlotShape, gives_candidates: bool) -> (&'static str, &'static str) {
    match shape {
        SlotShape::Score => ("a consideration's input", "a consideration needs a number"),
        SlotShape::Condition => ("a condition", "a condition needs a `bool`"),
        SlotShape::Target if gives_candidates => (
            "an activity's targets",
            "an activity's targets are entities",
        ),
        SlotShape::Target => ("a target", "a target needs an entity or a place"),
        SlotShape::Task => ("a task", "a task needs a function that returns `Outcome`"),
        SlotShape::Event => ("an event", "an event is one the component declares"),
    }
}

/// Whether `ty` is something a target hook can give: an entity (or something that
/// is one: a player's body, a placed thing, an entity of the host's) or a place,
/// or a `?` of one. An activity's candidates are entities only.
fn targetable(ty: Ty, entities_only: bool) -> bool {
    let ty = ty.inner().unwrap_or(ty);
    match ty {
        Ty::Entity | Ty::Player => true,
        Ty::Host(h) => match h.repr {
            Repr::Entity | Repr::Placed => true,
            Repr::Point => !entities_only,
            _ => false,
        },
        _ => false,
    }
}

/// The shape a function giving `ret` would fit, if any.
fn shape_of_result(ret: Ty, outcome: Option<Ty>) -> Option<SlotShape> {
    match ret {
        Ty::Int | Ty::Float => Some(SlotShape::Score),
        Ty::Bool => Some(SlotShape::Condition),
        t if Some(t) == outcome => Some(SlotShape::Task),
        t if targetable(t, false) => Some(SlotShape::Target),
        _ => None,
    }
}

/// What a name a brain file writes stands for.
enum Found {
    /// A member of the mod's component `ci`.
    Member(usize, HookMember),
    /// A function of the mod's component `ci`, named with `world.`: called on the
    /// world's carrier [H2].
    World(usize, usize),
    /// A dependency's function, by its index among the surfaces' ([`DepFn`]).
    Dep(usize),
    /// An error, said already.
    Reported,
}

// ---- Another mod's functions [X4] -------------------------------------------------

/// Whether dependency function `f` fits `place`'s shape, said at the brain file's
/// name when it doesn't: its mod's script is not this mod's to point at [H2, X4].
/// A score, a condition and a target must be ones its mod says compute only [H3].
fn fits_dep(
    place: &Place<'_>,
    f: &DepFn,
    prelude: &HostPrelude,
    out: &mut Vec<(String, Diagnostic)>,
) {
    let shape = place.slot.shape;
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let brain_file = file_name(place.file);
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    let outcome = prelude.host_ty("Outcome");
    let (where_, need) = place_words(shape, place.gives_candidates);
    let ok = match shape {
        SlotShape::Score => matches!(f.ret, Ty::Int | Ty::Float) || f.ret.is_quantity(),
        SlotShape::Condition => f.ret == Ty::Bool,
        SlotShape::Target => targetable(f.ret, place.gives_candidates),
        SlotShape::Task => Some(f.ret) == outcome,
        SlotShape::Event => false,
    };
    if !ok {
        let is = if f.ret == Ty::Unit {
            "gives nothing back".to_string()
        } else {
            let mut is = format!("returns `{}`", type_name(prelude, f.ret));
            if let Some(other) = shape_of_result(f.ret, outcome).filter(|s| *s != shape) {
                is.push_str(&format!(", so it is {}", other.a()));
            }
            is
        };
        say(Diagnostic::error(
            "P0482",
            at,
            format!("`{written}` {is}, but here it is {where_}: {need}."),
        ));
        return;
    }
    let what = shape.a();
    if shape == SlotShape::Score && f.ret.is_quantity() {
        say(Diagnostic::error(
            "P0485",
            at,
            format!(
                "`{written}` is {what} ({brain_file}): a score is a plain number, and it returns {}",
                a_type(prelude, f.ret)
            ),
        ));
        return;
    }
    if f.params.len() > 1 {
        say(Diagnostic::error(
            "P0486",
            at,
            format!(
                "`{written}` takes {} values, and the brain gives {what} one at most, its target",
                f.params.len()
            ),
        ));
        return;
    }
    if let Some(&p) = f.params.first() {
        let given = if place.gives_candidates {
            Candidate::None
        } else {
            place.candidate
        };
        let fine = match given {
            Candidate::None => false,
            Candidate::Entity => p == Ty::Entity,
            Candidate::Drop => p == Ty::Entity || Some(p) == prelude.host_ty("ItemDrop"),
        };
        if !fine {
            let why = match given {
                Candidate::None => "the brain gives it nothing here".to_string(),
                Candidate::Entity => format!(
                    "the brain gives it an `Entity` here, and it takes {}",
                    a_type(prelude, p)
                ),
                Candidate::Drop => format!(
                    "the brain gives it the drop it noticed here, an `ItemDrop` or an `Entity`, and it takes {}",
                    a_type(prelude, p)
                ),
            };
            say(Diagnostic::error(
                "P0486",
                at,
                format!("`{written}` is {what} ({brain_file}): {why}"),
            ));
            return;
        }
    }
    // It works things out only, by its mod's word: the brain file can't see its
    // body [H3].
    if matches!(
        shape,
        SlotShape::Score | SlotShape::Condition | SlotShape::Target
    ) && !f.computes_only
    {
        say(
            Diagnostic::error(
                "P0491",
                at,
                format!(
                    "`{written}` is {what} here, so it can only work things out, and `{}` doesn't say it computes only",
                    f.module
                ),
            )
            .help(format!(
                "A mod's surface marks each `pub` function that changes nothing; `{}` isn't marked. Name one that is, or do this in a task.",
                f.name
            )),
        );
    }
}

/// The member `name` of component `c`, if it has one a brain can name.
fn member_of(c: &ComponentSig, name: &str) -> Option<HookMember> {
    c.func(name)
        .filter(|(_, f)| own_fn(f))
        .map(|(i, _)| HookMember::Fn(i))
        .or_else(|| c.setting(name).map(|(i, _)| HookMember::Setting(i)))
        .or_else(|| c.var(name).map(|(i, _)| HookMember::Var(i)))
}

/// A function the component's own source writes (not one the build makes).
fn own_fn(f: &patina_sema::items::FnSig) -> bool {
    f.getter.is_none() && f.held.is_none() && f.default_of.is_none() && f.of_handler.is_none()
}

/// Every name of `c` a brain can name.
fn names_of(c: &ComponentSig) -> impl Iterator<Item = &str> {
    c.fns
        .iter()
        .filter(|f| own_fn(f))
        .map(|f| f.name.as_str())
        .chain(c.settings.iter().map(|s| s.name.as_str()))
        .chain(c.vars.iter().map(|v| v.name.as_str()))
}

const BOTH_WAYS: &str = "Brain files are checked against the scripts they name, both ways.";

/// What `place`'s name stands for, among the mod's components (`comps`, by index
/// in the mod's list); an error at the name when it is nothing a script of the mod
/// has.
fn resolve(
    place: &Place<'_>,
    prelude: &HostPrelude,
    components: &[ComponentSig],
    comps: &[usize],
    deps: &[DepFn],
    out: &mut Vec<(String, Diagnostic)>,
) -> Found {
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    // A world component's function: `world.Seasons.grazing_factor` [H2].
    if let Some(rest) = written.strip_prefix("world.") {
        return resolve_world(place, rest, components, comps, out);
    }
    // Another mod's function, against its surface [X4].
    if let Some((module, name)) = written.split_once(':') {
        if !prelude.deps.iter().any(|d| d == module) {
            say(
                Diagnostic::error("P0483", at, format!("this mod doesn't depend on `{module}`"))
                    .help(format!(
                        "add `{module}` under `[deps]` in mod.toml, or name a function of this mod's own: `Script(\"{name}\")`"
                    )),
            );
            return Found::Reported;
        }
        let (comp, fname) = match name.split_once('.') {
            Some((c, f)) => (Some(c), f),
            None => (None, name),
        };
        let theirs: Vec<(usize, &DepFn)> = deps
            .iter()
            .enumerate()
            .filter(|(_, d)| d.module == module)
            .collect();
        let found: Vec<usize> = theirs
            .iter()
            .filter(|(_, d)| d.name == fname && comp.is_none_or(|c| d.component == c))
            .map(|(i, _)| *i)
            .collect();
        match found.as_slice() {
            [one] => return Found::Dep(*one),
            [] => {
                let close = closest(fname, theirs.iter().map(|(_, d)| d.name.as_str()));
                let d = Diagnostic::error(
                    "P0480",
                    at,
                    format!("`{module}` has no `pub` function `{name}`"),
                );
                say(match close {
                    Some(c) => d
                        .help(format!("Did you mean `{c}`? {BOTH_WAYS}"))
                        .fix(format!("Use {module}:{c}"), at, format!("{module}:{c}")),
                    None => d.help(format!(
                        "A brain file names another mod's function when one of its `pub` components makes it `pub`. {BOTH_WAYS}"
                    )),
                });
            }
            [first, second, ..] => {
                let (a, b) = (&deps[*first].component, &deps[*second].component);
                say(Diagnostic::error(
                    "P0481",
                    at,
                    format!(
                        "`{fname}` is on both `{a}` and `{b}` of `{module}`: write `Script(\"{module}:{a}.{fname}\")`"
                    ),
                )
                .fix(
                    format!("Use {module}:{a}.{fname}"),
                    at,
                    format!("{module}:{a}.{fname}"),
                ));
            }
        }
        return Found::Reported;
    }
    // `Magpie.shininess`: always accepted.
    if let Some((comp, name)) = written.split_once('.') {
        let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
            let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
            let d = Diagnostic::error("P0480", at, format!("this mod has no component `{comp}`"));
            say(match close {
                Some(c) => d.help(format!("Did you mean `{c}`? {BOTH_WAYS}")),
                None => d.help(BOTH_WAYS),
            });
            return Found::Reported;
        };
        let c = &components[ci];
        if let Some(m) = member_of(c, name) {
            return Found::Member(ci, m);
        }
        let d = Diagnostic::error("P0480", at, format!("`{comp}` has no `{name}`"));
        say(match closest(name, names_of(c)) {
            Some(close) => d.help(format!("Did you mean `{close}`? {BOTH_WAYS}")).fix(
                format!("Use {comp}.{close}"),
                at,
                format!("{comp}.{close}"),
            ),
            None => d.help(BOTH_WAYS),
        });
        return Found::Reported;
    }
    let found: Vec<(usize, HookMember)> = comps
        .iter()
        .filter_map(|&ci| member_of(&components[ci], written).map(|m| (ci, m)))
        .collect();
    match found.as_slice() {
        [one] => Found::Member(one.0, one.1),
        [] => {
            // The closest name of any component, and the script that has it.
            let all: Vec<(&str, &str)> = comps
                .iter()
                .flat_map(|&ci| {
                    let c = &components[ci];
                    names_of(c).map(move |n| (n, c.file.as_str()))
                })
                .collect();
            let best = closest(written, all.iter().map(|(n, _)| *n))
                .and_then(|close| all.iter().find(|(n, _)| *n == close).copied());
            say(match best {
                Some((close, script)) => Diagnostic::error(
                    "P0480",
                    at,
                    format!("{} has no `{written}`.", file_name(script)),
                )
                .help(format!("Did you mean `{close}`? {BOTH_WAYS}"))
                .fix(format!("Use {close}"), at, close.to_string()),
                None => Diagnostic::error(
                    "P0480",
                    at,
                    format!("no script of this mod has `{written}`."),
                )
                .help(BOTH_WAYS),
            });
            Found::Reported
        }
        [first, second, ..] => {
            let (a, b) = (&components[first.0].name, &components[second.0].name);
            say(Diagnostic::error(
                "P0481",
                at,
                format!(
                    "`{written}` is on both `{a}` and `{b}`: write `Script(\"{a}.{written}\")`"
                ),
            )
            .fix(format!("Use {a}.{written}"), at, format!("{a}.{written}")));
            Found::Reported
        }
    }
}

/// `world.Seasons.grazing_factor`'s `Seasons.grazing_factor`: a function of one of
/// the mod's components, which the hook calls on the world's carrier [H2]. A world
/// component's setting or `var`, and a task on one, are refused as not built: a
/// hook reads another entity's vars only through a function, and a world task
/// would wait on the world's carrier, not the creature.
fn resolve_world(
    place: &Place<'_>,
    rest: &str,
    components: &[ComponentSig],
    comps: &[usize],
    out: &mut Vec<(String, Diagnostic)>,
) -> Found {
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    let Some((comp, name)) = rest.split_once('.') else {
        say(Diagnostic::error(
            "P0480",
            at,
            format!("`{written}` names no function: a world component's is `world.<Component>.<function>`"),
        )
        .help(BOTH_WAYS));
        return Found::Reported;
    };
    let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
        let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
        let d = Diagnostic::error("P0480", at, format!("this mod has no component `{comp}`"));
        say(match close {
            Some(c) => d.help(format!("Did you mean `{c}`? {BOTH_WAYS}")).fix(
                format!("Use world.{c}.{name}"),
                at,
                format!("world.{c}.{name}"),
            ),
            None => d.help(BOTH_WAYS),
        });
        return Found::Reported;
    };
    let c = &components[ci];
    match member_of(c, name) {
        Some(HookMember::Fn(fi)) => {
            if place.slot.shape == SlotShape::Task {
                say(Diagnostic::error(
                    "P0484",
                    at,
                    format!("a world component's task (`{written}`) isn't built in this compiler yet"),
                )
                .help("a task runs on the creature: name a function of one of the creature's components"));
                return Found::Reported;
            }
            Found::World(ci, fi)
        }
        Some(HookMember::Setting(_) | HookMember::Var(_)) => {
            say(Diagnostic::error(
                "P0484",
                at,
                format!("a world component's setting or `var` (`{written}`) isn't built as a hook in this compiler yet"),
            )
            .help(format!("give it from a function of `{comp}` and name that function")));
            Found::Reported
        }
        None => {
            let fns = c.fns.iter().filter(|f| own_fn(f)).map(|f| f.name.as_str());
            let d = Diagnostic::error("P0480", at, format!("`{comp}` has no function `{name}`"));
            say(match closest(name, fns) {
                Some(close) => d.help(format!("Did you mean `{close}`? {BOTH_WAYS}")).fix(
                    format!("Use world.{comp}.{close}"),
                    at,
                    format!("world.{comp}.{close}"),
                ),
                None => d.help(BOTH_WAYS),
            });
            Found::Reported
        }
    }
}

/// Whether member `m` of `c` fits `place`'s shape: an error at the brain file's name
/// when it is the wrong kind of thing, or at the script when its signature is
/// wrong. True when the hook is recorded.
fn fits(
    place: &Place<'_>,
    c: &ComponentSig,
    m: HookMember,
    prelude: &HostPrelude,
    out: &mut Vec<(String, Diagnostic)>,
) -> bool {
    let shape = place.slot.shape;
    let written = place.slot.name.as_str();
    let outcome = prelude.host_ty("Outcome");
    let (where_, need) = place_words(shape, place.gives_candidates);
    let wrong = |is: String, out: &mut Vec<(String, Diagnostic)>| {
        out.push((
            place.file.to_string(),
            Diagnostic::error(
                "P0482",
                place.slot.range,
                format!("`{written}` {is}, but here it is {where_}: {need}."),
            )
            .in_file(place.file),
        ));
        false
    };
    let f = match m {
        HookMember::Fn(fi) => &c.fns[fi],
        HookMember::Setting(si) => {
            let ty = c.settings[si].ty;
            if ty.is_error() {
                return false;
            }
            if shape == SlotShape::Target && targetable(ty, place.gives_candidates) {
                return true;
            }
            return wrong("is a setting".into(), out);
        }
        HookMember::Var(vi) => {
            let ty = c.vars[vi].ty;
            if ty.is_error() {
                return false;
            }
            if shape == SlotShape::Target && targetable(ty, place.gives_candidates) {
                return true;
            }
            return wrong("is a `var`".into(), out);
        }
    };
    // A type already reported where it is written.
    if f.ret.is_error() || f.params.iter().any(|p| p.ty.is_error()) {
        return false;
    }
    let ok = match shape {
        SlotShape::Score => matches!(f.ret, Ty::Int | Ty::Float) || f.ret.is_quantity(),
        SlotShape::Condition => f.ret == Ty::Bool,
        SlotShape::Target => targetable(f.ret, place.gives_candidates),
        SlotShape::Task => Some(f.ret) == outcome,
        SlotShape::Event => false,
    };
    if !ok {
        let is = if f.ret == Ty::Unit {
            "gives nothing back".to_string()
        } else {
            let mut is = format!("returns `{}`", type_name(prelude, f.ret));
            if let Some(other) = shape_of_result(f.ret, outcome).filter(|s| *s != shape) {
                is.push_str(&format!(", so it is {}", other.a()));
            }
            is
        };
        return wrong(is, out);
    }
    let script = |d: Diagnostic| (c.file.clone(), d.in_file(&c.file));
    let brain_file = file_name(place.file);
    let what = shape.a();
    // A score is a plain number [H3].
    if shape == SlotShape::Score && f.ret.is_quantity() {
        out.push(script(
            Diagnostic::error(
                "P0485",
                f.ret_range,
                format!(
                    "`{}` is a consideration ({brain_file}): a score is a plain number, and this is {}",
                    f.name,
                    a_type(prelude, f.ret)
                ),
            )
            .help("make it plain first: `distance / 1m`"),
        ));
        return false;
    }
    // What it is given: nothing, or the place's candidate.
    if let Some(extra) = f.params.get(1) {
        out.push(script(Diagnostic::error(
            "P0486",
            extra.name_range,
            format!(
                "`{}` is {what} ({brain_file}): the brain gives it one value at most, its target",
                f.name
            ),
        )));
        return false;
    }
    if let Some(p) = f.params.first() {
        let given = if place.gives_candidates {
            Candidate::None
        } else {
            place.candidate
        };
        let drop = prelude.host_ty("ItemDrop");
        let fine = match given {
            Candidate::None => false,
            Candidate::Entity => p.ty == Ty::Entity,
            Candidate::Drop => p.ty == Ty::Entity || Some(p.ty) == drop,
        };
        if !fine {
            let why = match given {
                Candidate::None if place.gives_candidates => {
                    "it gives the activity's targets, so it takes nothing".to_string()
                }
                Candidate::None => "its activity has no targets, so it takes nothing".to_string(),
                Candidate::Entity => format!(
                    "it is given its target, an `Entity`, and this is {}",
                    a_type(prelude, p.ty)
                ),
                Candidate::Drop => format!(
                    "it is given the drop its brain noticed, an `ItemDrop` or an `Entity`, and this is {}",
                    a_type(prelude, p.ty)
                ),
            };
            out.push(script(Diagnostic::error(
                "P0486",
                p.name_range,
                format!("`{}` is {what} ({brain_file}): {why}", f.name),
            )));
            return false;
        }
    }
    true
}

/// Every `Script("…")` of the mod's brain files against its components, both ways
/// [H2]: each name is something a component has, of the shape its place needs.
/// Each component learns the brains that name it and its hooks.
pub fn check_mod(
    prelude: &HostPrelude,
    assets: &Assets,
    components: &mut [ComponentSig],
    deps: &[DepFn],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let brains: Vec<&BrainDef> = assets.brains().collect();
    let trees: Vec<&TreeDef> = assets.trees().collect();
    if brains.is_empty() && trees.is_empty() {
        return out;
    }
    // Each brain as the creatures that run it have it: its parents merged in
    // [H2; shared and parent brains checked per creature].
    let merged: Vec<MergedBrain<'_>> = brains
        .iter()
        .filter_map(|b| patina_sema::brains::merged(assets, &b.key))
        .collect();
    let running: Vec<Vec<String>> = merged
        .iter()
        .map(|m| archetypes_running(assets, &m.key))
        .collect();
    let mut places: Vec<Place<'_>> = Vec::new();
    // Each `Script` once, in the order the files write them: a brain's, then a
    // state tree's.
    for b in &brains {
        for slot in &b.slots {
            places.push(Place {
                slot,
                file: &b.file,
                brains: vec![b.key.clone()],
                candidate: Candidate::None,
                gives_candidates: slot.shape == SlotShape::Target && slot.activity.is_some(),
                runs: Vec::new(),
            });
        }
    }
    let first_tree = places.len();
    for t in &trees {
        for slot in &t.slots {
            places.push(Place {
                slot,
                file: &t.file,
                brains: Vec::new(),
                candidate: Candidate::Entity,
                gives_candidates: false,
                runs: Vec::new(),
            });
        }
    }
    let at = |places: &[Place<'_>], file: &str, slot: &Slot| {
        places
            .iter()
            .position(|p| p.file == file && p.slot.range == slot.range)
    };
    // A brain's `Script` serves every brain whose merge keeps it: what it is given is
    // its activity's target in each.
    let mut given: Vec<Option<Candidate>> = vec![None; places.len()];
    for (m, archetypes) in merged.iter().zip(&running) {
        for (file, slot) in &m.slots {
            let Some(i) = at(&places, file, slot) else {
                continue;
            };
            let p = &mut places[i];
            if !p.brains.contains(&m.key) {
                p.brains.push(m.key.clone());
            }
            for a in archetypes {
                p.runs.push((a.clone(), m.key.clone()));
            }
            let c = slot
                .activity
                .as_deref()
                .and_then(|id| m.activity(id))
                .map_or(Candidate::None, |a| candidate_of_merged(m, a));
            given[i] = Some(given[i].map_or(c, |had| merge(had, c)));
        }
    }
    // A state tree's serves the brains whose activities run it.
    for t in &trees {
        let mut runs: Vec<String> = Vec::new();
        let mut archetypes: Vec<(String, String)> = Vec::new();
        let mut candidate: Option<Candidate> = None;
        for (m, by) in merged.iter().zip(&running) {
            for a in m.activities.iter().filter(|a| a.tree == t.key) {
                if !runs.contains(&m.key) {
                    runs.push(m.key.clone());
                    archetypes.extend(by.iter().map(|x| (x.clone(), m.key.clone())));
                }
                let c = candidate_of_merged(m, a);
                candidate = Some(candidate.map_or(c, |had| merge(had, c)));
            }
        }
        for slot in &t.slots {
            let Some(i) = at(&places[first_tree..], &t.file, slot) else {
                continue;
            };
            let p = &mut places[first_tree + i];
            p.brains = runs.clone();
            p.runs = archetypes.clone();
            // A tree no brain of the mod runs: any entity.
            given[first_tree + i] = Some(candidate.unwrap_or(Candidate::Entity));
        }
    }
    for (p, g) in places.iter_mut().zip(given) {
        if let Some(g) = g {
            p.candidate = g;
        }
        p.runs.sort();
        p.runs.dedup();
    }
    let comps: Vec<usize> = (0..components.len())
        .filter(|&i| components[i].is_component())
        .collect();
    let mut found: Vec<(usize, HookUse, Vec<String>)> = Vec::new();
    let mut heard: Vec<(usize, usize, String, Vec<String>)> = Vec::new();
    for place in &places {
        // An event the brain hears [H6]: one a component declares.
        if place.slot.shape == SlotShape::Event {
            if let Some((ci, ei)) = resolve_event(place, components, &comps, &mut out) {
                on_each_creature(place, prelude, assets, &components[ci].name, &mut out);
                heard.push((ci, ei, place.slot.name.clone(), place.brains.clone()));
            }
            continue;
        }
        let (ci, m, world) = match resolve(place, prelude, components, &comps, deps, &mut out) {
            Found::Member(ci, m) => {
                on_each_creature(place, prelude, assets, &components[ci].name, &mut out);
                (ci, m, false)
            }
            Found::World(ci, fi) => (ci, HookMember::Fn(fi), true),
            Found::Dep(i) => {
                on_each_creature(place, prelude, assets, &deps[i].component, &mut out);
                fits_dep(place, &deps[i], prelude, &mut out);
                continue;
            }
            Found::Reported => continue,
        };
        if fits(place, &components[ci], m, prelude, &mut out) {
            found.push((
                ci,
                HookUse {
                    written: place.slot.name.clone(),
                    member: m,
                    shape: place.slot.shape,
                    file: place.file.to_string(),
                    brain: place.brains.first().cloned(),
                    candidate: place.candidate,
                    line: place.slot.line,
                    world,
                },
                place.brains.clone(),
            ));
        }
    }
    for (ci, hook, brains) in found {
        let c = &mut components[ci];
        // A world component is the world's, not the creature's: its brains are
        // those of the creatures it is on.
        for b in brains.into_iter().filter(|_| !hook.world) {
            if !c.brains.contains(&b) {
                c.brains.push(b);
            }
        }
        c.hooks.push(hook);
    }
    for (ci, ei, written, brains) in heard {
        let c = &mut components[ci];
        for b in brains {
            if !c.brains.contains(&b) {
                c.brains.push(b);
            }
        }
        if !c
            .brain_events
            .iter()
            .any(|(e, w)| *e == ei && *w == written)
        {
            c.brain_events.push((ei, written));
        }
    }
    out
}

/// The event an impulse's or a transition's `Event([Script("…")])` names [H6]: one
/// a component of the mod declares, `Magpie.spooked` when two do. An error at the
/// name when there is none, or it is a world component's or another mod's, which
/// this compiler doesn't build.
fn resolve_event(
    place: &Place<'_>,
    components: &[ComponentSig],
    comps: &[usize],
    out: &mut Vec<(String, Diagnostic)>,
) -> Option<(usize, usize)> {
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    if written.starts_with("world.") || written.contains(':') {
        let whose = if written.contains(':') {
            "another mod's"
        } else {
            "a world component's"
        };
        say(Diagnostic::error(
            "P0484",
            at,
            format!("a brain hearing {whose} event (`{written}`) isn't built in this compiler yet"),
        )
        .help("name an event a component of this mod declares, or remember something: `brain.remember(@game:kind, value: …)` wakes the creature too"));
        return None;
    }
    let events_of = |ci: usize| components[ci].events.iter().map(|e| e.name.as_str());
    if let Some((comp, name)) = written.split_once('.') {
        let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
            let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
            let d = Diagnostic::error("P0480", at, format!("this mod has no component `{comp}`"));
            say(match close {
                Some(c) => d.help(format!("Did you mean `{c}`? {BOTH_WAYS}")),
                None => d.help(BOTH_WAYS),
            });
            return None;
        };
        if let Some(ei) = components[ci].events.iter().position(|e| e.name == name) {
            return Some((ci, ei));
        }
        let d = Diagnostic::error("P0480", at, format!("`{comp}` has no event `{name}`"));
        say(match closest(name, events_of(ci)) {
            Some(close) => d.help(format!("Did you mean `{close}`? {BOTH_WAYS}")).fix(
                format!("Use {comp}.{close}"),
                at,
                format!("{comp}.{close}"),
            ),
            None => d.help(format!(
                "An impulse hears an `event` the component declares. {BOTH_WAYS}"
            )),
        });
        return None;
    }
    let found: Vec<(usize, usize)> = comps
        .iter()
        .filter_map(|&ci| {
            components[ci]
                .events
                .iter()
                .position(|e| e.name == written)
                .map(|ei| (ci, ei))
        })
        .collect();
    match found.as_slice() {
        [one] => Some(*one),
        [] => {
            let all: Vec<&str> = comps.iter().flat_map(|&ci| events_of(ci)).collect();
            let d = Diagnostic::error(
                "P0480",
                at,
                format!("no script of this mod declares an event `{written}`."),
            );
            say(match closest(written, all.iter().copied()) {
                Some(close) => d
                    .help(format!("Did you mean `{close}`? {BOTH_WAYS}"))
                    .fix(format!("Use {close}"), at, close.to_string()),
                None => d.help(format!(
                    "An impulse hears an `event` a component declares: `event spooked()`. {BOTH_WAYS}"
                )),
            });
            None
        }
        [first, second, ..] => {
            let (a, b) = (&components[first.0].name, &components[second.0].name);
            say(Diagnostic::error(
                "P0481",
                at,
                format!(
                    "`{written}` is an event of both `{a}` and `{b}`: write `Script(\"{a}.{written}\")`"
                ),
            )
            .fix(format!("Use {a}.{written}"), at, format!("{a}.{written}")));
            None
        }
    }
}
