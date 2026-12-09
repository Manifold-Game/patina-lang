//! A net program's scripts to checked, linked mods, and to what the interpreter tier
//! lowers: the compiler's database over the net host's backend.
//!
//! A program is one mod, its later versions each after a `// next version` line
//! ([`patina_toy::run::versions`]), each version built against the shape ledger the
//! one before it recorded, so its saved parts take their versions there and its
//! `upgrade(old)` reads what they saved. Or it is several mods, each after a
//! `// mod <id> [uses <dep>, …]` line ([`patina_toy::mods::parse`]), each built
//! against the interfaces of the mods before it that it uses; a program of several
//! mods has one version of each.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use patina_backend::{HostBackend, Linked, ShapeLedger};
use patina_db::{Analysis, Db};
use patina_link::generic::GenericLinked;
use patina_link::generic::calls::{CallTable, Router};
use patina_sema::{Diagnostic, UnitSig, unit_identity};
use patina_toy::mods;
use patina_toy::run::{NEXT_VERSION, versions};

use super::{Nodes, Plan, Schedule};
use crate::NetHost;

/// The id a net program of one mod is built with: what its tables and keys are
/// named by.
pub const MOD_ID: &str = "net";

/// One version of a mod, built and checked.
pub struct Built {
    /// The component and its core module.
    pub linked: Linked,
    /// The mod's parts, whose handlers say what the runner runs and when.
    pub units: Vec<UnitSig>,
    /// What the database's front end made of it: what the interpreter tier lowers.
    pub analysis: Arc<Analysis>,
}

impl Built {
    /// The build's generic link: its call table, and its units' versions.
    pub fn generic(&self) -> Result<&GenericLinked, String> {
        GenericLinked::of(&self.linked).ok_or_else(|| "the build is no generic link".into())
    }

    /// The call table the build gave: what the host's router registers.
    pub fn table(&self) -> Result<CallTable, String> {
        Ok(self.generic()?.calls.clone())
    }
}

/// One mod the run loads: its id, the mods it uses (each with whether it is
/// optional), and its versions, built: the first, then each a release takes up.
pub struct Mod {
    pub id: String,
    pub deps: BTreeMap<String, bool>,
    pub versions: Vec<Built>,
}

/// A net program, built: what it runs, and the mods it loads, in order.
pub struct Program {
    pub plan: Plan,
    pub mods: Vec<Mod>,
}

/// The net host's backend, as the databases take it.
fn backend() -> Arc<dyn HostBackend> {
    NetHost.backend() as Arc<dyn HostBackend>
}

/// A database over the net host with `text` as the mod's one script.
fn db(text: &str) -> Db {
    let mut db = Db::new(backend());
    db.set_file("scripts/main.pta", text.to_string());
    db
}

/// `text` built and checked as one mod ([`MOD_ID`]) against `ledger`, the shape
/// ledger of its earlier releases: the build, and the ledger a release of it records.
/// Fails with the build's diagnostics, `render` writing them, when one is an error.
fn build_against(
    text: &str,
    ledger: &ShapeLedger,
    render: &dyn Fn(&str, &[Diagnostic]) -> String,
) -> Result<(Built, ShapeLedger), String> {
    let build = db(text).build(MOD_ID, ledger);
    let linked = match build.linked {
        Some(l) if !build.has_errors() => l,
        _ => return Err(render(text, &build.diagnostics)),
    };
    let units = GenericLinked::of(&linked)
        .map(|g| g.units.clone())
        .unwrap_or_default();
    let mut checker = db(text);
    checker.set_keep_analysis(true);
    let checked = checker.check(MOD_ID, ledger);
    if checked.has_errors() {
        return Err(render(text, &checked.diagnostics));
    }
    let analysis = checker.analysis().ok_or("the check kept nothing")?;
    let built = Built {
        linked,
        units,
        analysis,
    };
    Ok((built, build.ledger))
}

/// `text` built and checked as one mod ([`MOD_ID`]), as its first release.
pub fn build(text: &str, render: &dyn Fn(&str, &[Diagnostic]) -> String) -> Result<Built, String> {
    build_against(text, &ShapeLedger::default(), render).map(|(b, _)| b)
}

impl Program {
    /// The program `text`, built: its plan, and its mods with their versions.
    /// `render` writes a mod's mistakes.
    pub fn of(
        text: &str,
        render: &dyn Fn(&str, &[Diagnostic]) -> String,
    ) -> Result<Program, String> {
        let plan = Plan::of_script(text)?;
        let specs = mods::parse(text)?;
        if specs.is_empty() {
            let mut ledger = ShapeLedger::default();
            let mut built = Vec::new();
            for version in versions(text) {
                let (b, next) = build_against(&version, &ledger, render)?;
                built.push(b);
                ledger = next;
            }
            let only = Mod {
                id: MOD_ID.into(),
                deps: BTreeMap::new(),
                versions: built,
            };
            return Ok(Program {
                plan,
                mods: vec![only],
            });
        }
        if specs
            .iter()
            .any(|s| s.text.lines().any(|l| l.trim() == NEXT_VERSION))
        {
            return Err("a net program of several mods releases none (`// next version`)".into());
        }
        let backend = backend();
        let built = mods::build_all_on(&backend, &specs, render)?;
        let analyses = mods::analyse_all_on(&backend, &specs, render)?;
        let mods = (specs.into_iter().zip(built).zip(analyses))
            .filter(|((s, _), _)| !s.unloaded)
            .map(|((s, b), analysis)| Mod {
                id: s.id,
                deps: s.deps,
                versions: vec![Built {
                    linked: b.linked,
                    units: b.units,
                    analysis,
                }],
            })
            .collect();
        Ok(Program { plan, mods })
    }

    /// The mods' ids and parts at version `v` of the first mod (the others have
    /// one): what schedules and the plan's names are read against.
    fn parts(&self, v: usize) -> Vec<(&str, &[UnitSig])> {
        (self.mods.iter().enumerate())
            .map(|(m, md)| {
                let at = if m == 0 { v } else { 0 };
                (md.id.as_str(), md.versions[at].units.as_slice())
            })
            .collect()
    }

    /// Each node's handle, with the parts it carries, read against the first
    /// version.
    pub fn nodes(&self) -> Result<Nodes, String> {
        self.plan.carried(&self.parts(0))
    }

    /// Each node's handle, with the identities of the parts it carries
    /// (`bells::Bell`, [`patina_sema::unit_identity`]): how the net host knows each
    /// part, and finds and keeps it by, whichever mod's code asks and however it
    /// wrote the part's name.
    pub fn node_identities(&self) -> Result<Vec<(u64, BTreeSet<String>)>, String> {
        let identity = |(m, name): (usize, String)| unit_identity(&self.mods[m].id, &name);
        Ok((self.nodes()?.into_iter())
            .map(|(h, cs)| (h, cs.into_iter().map(identity).collect()))
            .collect())
    }

    /// The schedule of each version, the first then each a release takes up, at the
    /// net host's rate.
    pub fn schedules(&self) -> Result<Vec<Schedule>, String> {
        let rate = NetHost.rate() as u32;
        let versions = self.mods.first().map_or(1, |m| m.versions.len());
        (0..versions)
            .map(|v| Schedule::of(&self.parts(v), rate))
            .collect()
    }

    /// The host's router of instances at version `v` of the first mod, each mod
    /// registered in order by its call table, with its dependencies.
    pub fn router(&self, v: usize) -> Result<Router, String> {
        let mut r = Router::by_handle();
        for (m, md) in self.mods.iter().enumerate() {
            let at = if m == 0 { v } else { 0 };
            r.register(&md.id, &md.deps, md.versions[at].table()?)?;
        }
        Ok(r)
    }

    /// Each unit's version at version `v` of the first mod
    /// (`GenericLinked::versions`): what a release reads against what the copies
    /// kept.
    pub fn unit_versions(&self, v: usize) -> Result<Vec<u16>, String> {
        Ok(self.mods[0].versions[v].generic()?.versions.clone())
    }

    /// Drive `tier` through the plan: [`super::drive`] with the program's
    /// schedules and nodes.
    pub fn drive(&self, tier: &mut dyn super::NodeTier) -> Result<super::Transcript, String> {
        super::drive(tier, &self.schedules()?, &self.plan, &self.nodes()?)
    }
}
