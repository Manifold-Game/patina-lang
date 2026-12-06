//! The `Script("…")`s a mod's data files write, checked against its components
//! once they are known [Q1]: each names a world component's function that only
//! works things out, given a `Player` and giving a `bool`.

use std::collections::BTreeSet;

use patina_sema::data::{ScriptUse, own_script_fn, script_shaped};
use patina_sema::diag::Diagnostic;
use patina_sema::items::closest;

/// Each `Script("…")` the mod's data files write, against its components [Q1]: a
/// world component's function (`world.Homes.has_bed`) that computes only, by H3's
/// rule, as `computes_only` says, `(component, function)` by index, given a `Player`
/// and giving a `bool`, as code calls it [the owner's decision, 2026-12-04]. The
/// data file is checked against the scripts it names, both ways: a function deleted
/// or renamed is an error in the data file. Errors are P0624, at the name. A `Script`
/// in a dependency's struct is checked alike: it names this mod's function, which the
/// dependency's code calls through the engine [Q1; the owner's decision,
/// 2026-12-05].
pub fn check_scripts(
    uses: &[ScriptUse],
    components: &[patina_sema::items::ComponentSig],
    computes_only: &BTreeSet<(usize, usize)>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let comps: Vec<usize> = (0..components.len())
        .filter(|&i| components[i].is_component() && components[i].foreign.is_none())
        .collect();
    let own = own_script_fn;
    for u in uses {
        let (written, at) = (u.name.as_str(), u.range);
        let mut say = |d: Diagnostic| out.push(d.in_file(&u.file));
        let Some(rest) = written.strip_prefix("world.") else {
            // A bare name: the world component that has it, when one does.
            let has: Vec<&str> = comps
                .iter()
                .filter(|&&ci| {
                    components[ci]
                        .fns
                        .iter()
                        .any(|f| own(f) && f.name == written)
                })
                .map(|&ci| components[ci].name.as_str())
                .collect();
            let d = Diagnostic::error(
                "P0624",
                at,
                format!(
                    "`{written}` isn't a world component's function: data names one `world.<Component>.<function>`"
                ),
            );
            say(match has.as_slice() {
                [c] => d.fix(
                    format!("Use world.{c}.{written}"),
                    at,
                    format!("world.{c}.{written}"),
                ),
                _ => d,
            });
            continue;
        };
        let Some((comp, name)) = rest.split_once('.') else {
            say(Diagnostic::error(
                "P0624",
                at,
                format!(
                    "`{written}` names no function: data names one `world.<Component>.<function>`"
                ),
            ));
            continue;
        };
        let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
            let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
            let d = Diagnostic::error("P0624", at, format!("this mod has no component `{comp}`"));
            say(match close {
                Some(c) => d.help(format!("did you mean `{c}`?")).fix(
                    format!("Use world.{c}.{name}"),
                    at,
                    format!("world.{c}.{name}"),
                ),
                None => d,
            });
            continue;
        };
        let c = &components[ci];
        let Some(fi) = c.fns.iter().position(|f| own(f) && f.name == name) else {
            let close = closest(
                name,
                c.fns.iter().filter(|f| own(f)).map(|f| f.name.as_str()),
            );
            let d = Diagnostic::error("P0624", at, format!("`{comp}` has no function `{name}`"))
                .help("data files are checked against the scripts they name, both ways");
            say(match close {
                Some(f) => d
                    .help(format!("did you mean `{f}`? Data files are checked against the scripts they name, both ways."))
                    .fix(format!("Use world.{comp}.{f}"), at, format!("world.{comp}.{f}")),
                None => d,
            });
            continue;
        };
        let f = &c.fns[fi];
        if !script_shaped(f) && !f.ret.is_error() && f.params.iter().all(|p| !p.ty.is_error()) {
            say(
                Diagnostic::error(
                    "P0624",
                    at,
                    format!(
                        "code calls a `Script` with a player for a `bool`, and `{comp}.{name}` isn't `fn {name}(player: Player) -> bool`"
                    ),
                )
                .help("give it one parameter, a `Player`, and make it return a `bool`"),
            );
            continue;
        }
        if !computes_only.contains(&(ci, fi)) {
            say(
                Diagnostic::error(
                    "P0624",
                    at,
                    format!("`{comp}.{name}` changes something, and a function data names may only work things out"),
                )
                .help("it is asked whenever its holder looks, so its answer can't depend on how often: read the world and change nothing (no `wait`, var changes, `emit`, `start` or `random`)"),
            );
        }
    }
    out
}
