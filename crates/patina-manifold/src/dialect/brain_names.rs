//! What the last build's brain files named, kept for the next [H2, open question
//! 10]: a member taken away since, while a brain file still names it, is the
//! script's error too, at its component (in `patina watch` and the studio, which
//! hold the last build).

use std::collections::BTreeMap;

use patina_sema::brains::{HookMember, SlotShape};
use patina_sema::diag::Diagnostic;
use patina_sema::items::{Assets, ComponentSig};

/// The members the last build's brain files named, by the brain file and the name
/// as written. Kept in the dialect's memory between builds.
#[derive(Debug, Default)]
pub struct BrainNames(BTreeMap<(String, String), BrainName>);

/// A member a brain file named in the last build: the component and member it was,
/// its place's shape, and its line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct BrainName {
    component: String,
    member: String,
    shape: SlotShape,
    line: u32,
}

impl BrainNames {
    /// The members the last build's brain files named that this build's
    /// components no longer have, while the brain files still name them: an error
    /// at each one's component. Then this build's names are remembered for the
    /// next.
    pub fn gone(&mut self, assets: &Assets, components: &[ComponentSig]) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let named = |file: &str, written: &str| {
            assets
                .brains()
                .flat_map(|b| b.slots.iter().map(move |s| (&b.file, s)))
                .chain(
                    assets
                        .trees()
                        .flat_map(|t| t.slots.iter().map(move |s| (&t.file, s))),
                )
                .any(|(f, s)| f == file && s.name == written)
        };
        for ((file, written), was) in &self.0 {
            let Some(c) = components
                .iter()
                .find(|c| c.is_component() && c.name == was.component)
            else {
                continue;
            };
            if c.member_range(&was.member).is_some() || !named(file, written) {
                continue;
            }
            let leaves = match was.shape {
                SlotShape::Score => "that consideration with no score",
                SlotShape::Condition => "that condition with no answer",
                SlotShape::Target => "that target with nothing to point at",
                SlotShape::Task => "that state with no task",
                SlotShape::Event => "that event unheard",
            };
            out.push(
                Diagnostic::error(
                    "P0490",
                    c.name_range,
                    format!(
                        "`{}` is named by {} (line {}): removing it leaves {leaves}",
                        was.member,
                        patina_sema::brains::file_name(file),
                        was.line
                    ),
                )
                .help("put it back, or change the brain file: until then the brain's slot takes its default")
                .in_file(&c.file),
            );
        }
        self.0.clear();
        for c in components.iter().filter(|c| c.is_component()) {
            for h in &c.hooks {
                let member = match h.member {
                    HookMember::Fn(i) => c.fns[i].name.clone(),
                    HookMember::Setting(i) => c.settings[i].name.clone(),
                    HookMember::Var(i) => c.vars[i].name.clone(),
                };
                self.0.insert(
                    (h.file.clone(), h.written.clone()),
                    BrainName {
                        component: c.name.clone(),
                        member,
                        shape: h.shape,
                        line: h.line,
                    },
                );
            }
        }
        out
    }
}
