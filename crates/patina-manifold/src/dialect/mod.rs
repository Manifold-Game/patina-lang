//! Manifold's checker rules: the [`Dialect`] the Manifold host gives the compiler.
//!
//! The core checks what every host's mods share: types, flow, effects, waiting.
//! What only Manifold's mods have is checked here, through the dialect's hooks:
//!
//! - as each declaration of its kinds is read ([`Dialect::item`]): what a block, an
//!   item, a brush, a gizmo and client code may declare and hear, and the data a
//!   block and an item keep [B1, B2, items-1, E1 to E6, P6];
//! - over the whole mod's signatures ([`Dialect::mod_signatures`]): editor code's
//!   gizmos and brushes [E1 to E5], and brain files against the components both
//!   ways [H2];
//! - at the calls of its host forms ([`Dialect::resolve`], [`forms`]): a request
//!   sent [A7], a loot roll [B7], an analytics event [TIER-2 A4], a spawn's first
//!   values [TIER-2 D6] and a screen opened [C5];
//! - at the end of each typed body ([`Dialect::finish_body`]): a block's properties
//!   kept in range [B2];
//! - the bodies the compiler makes ([`Dialect::made_bodies`]): a getter for what a
//!   brain names as a target [H2], and the world check a block timer opens with
//!   [B4];
//! - over every body of the mod ([`Dialect::mod_bodies`]): predicted code [P2, P3],
//!   client code [P6], editor code [E1 to E5], a request's values [A7], brain hooks
//!   [H3, H4], the scripts data files name [Q1], and after the other files, the
//!   platform permissions the code needs [FL C09] and a dependency's amount minted
//!   without its owner's grant [E7].

pub mod blocks;
pub mod body;
pub mod brain_getters;
pub mod brain_names;
pub mod brains;
pub mod client;
pub mod codes;
pub mod declarations;
pub mod editor;
pub mod forms;
pub mod hooks;
pub mod mint_grants;
pub mod names;
pub mod nodes;
pub mod permissions;
pub mod predict;
pub mod ranges;
pub mod screen_values;
pub mod scripts;
pub mod timers;

use crate::kinds::ManifoldKinds;
use patina_sema::dialect::{
    BodyApi, BodyHead, BodyStart, Dialect, DialectMemory, EffectAtom, HostProfile, ItemApi,
    ItemStep, MadeIn, ModBodies, ModOutputs, ModSigs, Query, Summaries, Verdict,
};
use patina_sema::{BodyRef, Diagnostic, TypedBody};
use patina_syntax::TextRange;

use brain_names::BrainNames;

/// Manifold's checker rules (module docs).
#[derive(Clone, Copy, Debug, Default)]
pub struct ManifoldDialect;

/// The Manifold host's profile: its name and the codes its rules raise.
static PROFILE: HostProfile = HostProfile {
    name: "manifold",
    codes: codes::CODES,
    borrows: codes::BORROWED,
};

impl Dialect for ManifoldDialect {
    fn profile(&self) -> &HostProfile {
        &PROFILE
    }

    /// What the last build's brain files named ([`BrainNames`]).
    fn new_memory(&self) -> DialectMemory {
        Box::new(BrainNames::default())
    }

    /// Each kind's declarations as the core reads them ([`declarations`]): blocks [B1, B2],
    /// items [items-1], editor code [E1 to E6] and client code [P6].
    #[inline(never)]
    fn item(&self, cx: &mut ItemApi<'_, '_>, step: ItemStep<'_, '_>) -> bool {
        declarations::item(cx, step)
    }

    #[inline(never)]
    fn mod_signatures(&self, m: &mut ModSigs<'_>, out: &mut Vec<Diagnostic>) {
        // Editor code [E1 to E5]: each gizmo reads its component's settings and vars,
        // and each brush has the shape a stroke runs.
        for (file, d) in editor::gizmo_targets(m.units_mut()) {
            out.push(d.in_file(&file));
        }
        for (file, d) in editor::check_brushes(m.prelude(), m.units()) {
            out.push(d.in_file(&file));
        }
        // The mod's brain files against its components, both ways: each
        // `Script("…")` names something of the shape its place needs, and each
        // component learns its brains and hooks [H2].
        let (prelude, assets, deps) = (m.prelude(), m.assets(), m.deps());
        for (file, d) in brains::check_mod(prelude, assets, m.units_mut(), deps) {
            out.push(d.in_file(&file));
        }
        // A member the last build's brain files named, taken away since (in
        // `patina watch` and the studio, which hold the last build): the script's
        // error too, at its component [H2, open question 10].
        let mut names = std::mem::take(m.memory::<BrainNames>());
        out.extend(names.gone(assets, m.units()));
        *m.memory::<BrainNames>() = names;
    }

    /// Manifold's host forms ([`forms`]): `requests.send`, `Loot.roll`,
    /// `analytics.emit`, `world.spawn` and `open_screen`; and its names beyond its
    /// kinds' receivers ([`names`]): `team`, and what is no entity.
    #[inline(never)]
    fn resolve(&self, cx: &mut BodyApi<'_>, q: Query<'_>) -> Option<patina_sema::thir::Expr> {
        match q {
            Query::HostForm(call) => forms::check(cx, call),
            Query::Name(t, range) => names::name(cx, t, range),
            Query::Member {
                receiver,
                name,
                called,
            } => body::player_only(cx, receiver, name, called),
        }
    }

    /// What Manifold keeps of a body ([`body::BodyState`]), and whether its code
    /// may wait.
    #[inline(never)]
    fn enter_body(&self, head: &BodyHead<'_>) -> BodyStart {
        body::enter(head)
    }

    /// Manifold's rules where an effect is written ([`body::effect`]): waits in
    /// predicted, item, `on catch_up`, editor and block timer code, `server { }`,
    /// amounts assigned, a team's members changed and a brain task's ways out.
    #[inline(never)]
    fn effect(&self, cx: &mut BodyApi<'_>, atom: &EffectAtom<'_>, at: TextRange) -> Verdict {
        body::effect(cx, atom, at)
    }

    /// A timer's run, the members only players have, and a block's properties kept
    /// in range ([`body::finish`]).
    #[inline(never)]
    fn finish_body(&self, cx: &mut BodyApi<'_>, stmts: &mut Vec<patina_sema::thir::Stmt>) {
        body::finish(cx, stmts);
    }

    #[inline(never)]
    fn made_bodies(&self, m: &MadeIn<'_>) -> Vec<(usize, BodyRef, TypedBody)> {
        // What the compiler makes for a target a brain names that is a setting or a
        // `var` [H2]: a body of its component, lowered with the others.
        let mut made: Vec<(usize, BodyRef, TypedBody)> =
            brain_getters::target_getters(m.prelude, m.units)
                .into_iter()
                .enumerate()
                .map(|(k, (ci, body))| (ci, BodyRef::Getter(k), body))
                .collect();
        // A block timer whose code opens with a check that reads only the world: the
        // check, a function of its own, which the block system asks once for the
        // type's blocks due in one world in one tick (the engine note of B4).
        for (ci, which, body) in m.bodies {
            let BodyRef::Fn(fi) = which else {
                continue;
            };
            let c = &m.units[*ci];
            let Some(hi) = c.fns.get(*fi).and_then(|f| f.timer) else {
                continue;
            };
            if !c.is_block() {
                continue;
            }
            let Some(h) = c.handlers.get(hi) else {
                continue;
            };
            if let Some(check) = blocks::world_check_body(body, &h.qualified, m.prelude) {
                made.push((*ci, BodyRef::Check(hi), check));
            }
        }
        made
    }

    #[inline(never)]
    fn mod_bodies(&self, m: &ModBodies<'_>, sums: &Summaries<'_>, out: &mut ModOutputs) {
        let (diags, effects, predictable) = predicted(m);
        out.diagnostics.extend(diags);
        out.effects = effects;
        out.predictable = predictable;
        out.diagnostics.extend(client_code(m));
        out.diagnostics.extend(editor_code(m));
        out.diagnostics.extend(screen_values(m));
        // A brain's hooks: a score, a condition and a target compute only; a task
        // neither waits until something is true nor starts a task [H3, H4].
        out.diagnostics
            .extend(hooks::check(m.units, sums.purity, m.texts));
        out.diagnostics.extend(scripts::check_scripts(
            m.scripts,
            m.units,
            &sums.purity.computes_only(),
        ));
        out.after_files.extend(permissions(m));
        // Minting a dependency's amount takes its owner's grant [E7; rung 13].
        out.after_files.extend(mint_grants::check(m));
    }
}

/// Predicted code [P2, P3]: its diagnostics, each predicted handler's effects, and
/// which functions predicted code in another mod may call.
fn predicted(m: &ModBodies<'_>) -> predict::Checked {
    let ins: Vec<predict::BodyIn<'_>> = m
        .bodies()
        .iter()
        .map(|b| predict::BodyIn {
            component: b.unit,
            which: match b.which {
                BodyRef::Handler(h) => predict::Which::Handler(h),
                BodyRef::Fn(f) => predict::Which::Fn(f),
                BodyRef::Upgrade
                | BodyRef::Getter(_)
                | BodyRef::Check(_)
                | BodyRef::Instance(..) => predict::Which::Other,
            },
            body: b.body,
            file: b.file,
        })
        .collect();
    predict::check(m.units, m.prelude, m.mod_id, &ins, m.texts)
}

/// Client code only changes how things look [P6; rung 14].
fn client_code(m: &ModBodies<'_>) -> Vec<Diagnostic> {
    let ins: Vec<client::BodyIn<'_>> = m
        .bodies()
        .iter()
        .map(|b| client::BodyIn {
            component: b.unit,
            func: match b.which {
                BodyRef::Fn(f) => Some(f),
                _ => None,
            },
            body: b.body,
            file: b.file,
        })
        .collect();
    client::check(m.units, m.prelude, &ins)
}

/// Editor code paints through its stroke and draws handles; nothing else reaches
/// it, and it reaches nothing else [E1 to E5; rung 16].
fn editor_code(m: &ModBodies<'_>) -> Vec<Diagnostic> {
    let ins: Vec<editor::BodyIn<'_>> = m
        .bodies()
        .iter()
        .map(|b| editor::BodyIn {
            component: b.unit,
            body: b.body,
            file: b.file,
            function: match b.which {
                BodyRef::Fn(fi) => m.units[b.unit].fns.get(fi).map(|f| f.name.as_str()),
                _ => None,
            },
        })
        .collect();
    editor::check(m.units, m.prelude, &ins)
}

/// A request's values came from a player's screen: kept unchecked is P0519 [A7].
fn screen_values(m: &ModBodies<'_>) -> Vec<Diagnostic> {
    let ins: Vec<screen_values::BodyIn<'_>> = m
        .bodies()
        .iter()
        .map(|b| screen_values::BodyIn {
            component: b.unit,
            which: match b.which {
                BodyRef::Handler(h) => screen_values::Which::Handler(h),
                BodyRef::Fn(f) => screen_values::Which::Fn(f),
                _ => screen_values::Which::Other,
            },
            body: b.body,
            file: b.file,
        })
        .collect();
    screen_values::check(m.units, m.prelude, &ins)
}

/// What the mod's calls need of the platform, against what its `mod.toml` asks for
/// in `uses` [FL C09]: in a build that read one (a mod folder's, the language
/// server's). With none there is nothing to hold the calls against.
fn permissions(m: &ModBodies<'_>) -> Vec<Diagnostic> {
    let Some(manifest) = m.manifest else {
        return Vec::new();
    };
    use permissions::Of;
    let ins: Vec<permissions::BodyIn<'_>> = m
        .bodies()
        .iter()
        .map(|b| permissions::BodyIn {
            body: b.body,
            file: b.file,
            component: b.unit,
            of: match b.which {
                BodyRef::Handler(hi) => Of::Handler(hi),
                BodyRef::Fn(fi) | BodyRef::Instance(fi, _) => Of::Fn(fi),
                _ => Of::Other,
            },
        })
        .collect();
    permissions::check(
        m.prelude,
        m.units,
        &ins,
        &permissions::Asked {
            uses: m.uses,
            held: crate::package::held_without_asking(manifest),
            manifest: Some(manifest),
            block_state: crate::blocks::BUILD_STATE,
        },
    )
}
