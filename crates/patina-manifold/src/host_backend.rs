//! Manifold's backend as the compiler's core sees it: [`HostBackend`] for
//! [`Backend`], and what Manifold keeps of a link besides what every host gives
//! ([`Packaged`]).

use std::any::Any;
use std::collections::BTreeMap;

use patina_backend::{
    DataFiles, HostBackend, HostMemory, LinkInput, Linked, NamesIn, PartKinds, PreludeSource,
    SavedPart, ScreensIn, ShapeLedger, Written,
};
use patina_host::HostBundle;
use patina_ir::lower::Names;
use patina_sema::{ComponentSig, Diagnostic, HostPrelude};
use patina_syntax::TextRange;

use crate::decls::{self, Part};
use crate::{Backend, bindings, brushes, package, ron, screens, tasks, upgrade};

/// The name Manifold's prelude goes by, as source: the file an editor shows for a
/// definition in the host.
pub const PRELUDE_NAME: &str = "manifold.pta";

/// What Manifold makes of a link besides the component and its data files
/// ([`Linked::host`]): reached from a [`Linked`] by [`ManifoldLinked::manifold`].
pub struct Packaged {
    /// The mod's declarations: its parts, systems, handlers and the rest, as the
    /// engine reads them.
    pub declarations: Vec<u8>,
    /// The contract summary written beside the component (`contract.toml`).
    pub contract_toml: String,
    /// The extension points the mod's code extends, for the mod's `[[extends]]`:
    /// `enki:brush` at `^1.1`, with its fuel hint, for a mod with brushes [E1; rung
    /// 16].
    pub extends: Vec<brushes::Extends>,
    /// The module declares [`tasks::PLAYER_FRAME`]'s wait site: a publish records
    /// so in the shape ledger, and every later release keeps declaring it [Q36].
    pub player_frame: bool,
}

/// Manifold's part of a [`Linked`] that Manifold's backend made.
pub trait ManifoldLinked {
    /// What Manifold made of the link besides the component ([`Packaged`]).
    ///
    /// Panics for a link another backend made.
    fn manifold(&self) -> &Packaged;
}

impl ManifoldLinked for Linked {
    fn manifold(&self) -> &Packaged {
        self.host
            .downcast_ref::<Packaged>()
            .expect("a link Manifold's backend made")
    }
}

/// The parts of `c` whose state Manifold saves, as the shape ledger versions them:
/// an item's state parts that hold something [items-1, I-E8], any other holder's
/// parts ([`decls::parts`]).
pub fn saved_parts(c: &ComponentSig) -> Vec<Part> {
    if c.is_item() {
        crate::item_kinds::item_parts(c)
            .into_iter()
            .filter(|p| !p.settings && !p.vars.is_empty())
            .collect()
    } else {
        decls::parts(c)
    }
}

/// Whether `part` of `c` is declared otherwise than its saved value: a synced
/// optional of a niche, which is the engine's `Option` in a part a screen reads
/// and which a row without kinds declared as its value [R9-4].
fn retagged(c: &ComponentSig, part: &Part) -> bool {
    part.screen_reads()
        && part
            .vars
            .iter()
            .any(|&i| decls::tagged_niche(part.member(c, i).1))
}

/// What a build carries from the mod's earlier releases, read from its shape
/// ledger ([`LinkInput::ledger`]).
pub(crate) struct Carried {
    /// A release of the mod declared [`tasks::PLAYER_FRAME`]'s wait site (its
    /// shape ledger's [`tasks::PLAYER_FRAME_ROW`]): this build keeps declaring it,
    /// and keeps reading it off a paused task's stack, so no task a release paused
    /// is lost [B6; the owner's Q36, 2026-12-05].
    pub player_frame: bool,
    /// By component index, each synced optional of a niche an older release saved
    /// by its value alone, which this build declares as the engine's `Option`: the
    /// saved field's name and the var's index. The component's upgrade answers a
    /// saved 0 with `None` ([`upgrade::Upgrade::carries`]) [R9-4].
    pub niche_carries: BTreeMap<usize, Vec<(String, usize)>>,
}

impl Carried {
    pub(crate) fn of(input: &LinkInput<'_>) -> Self {
        let mut niche_carries: BTreeMap<usize, Vec<(String, usize)>> = BTreeMap::new();
        for (ci, c) in input.components.iter().enumerate() {
            if c.foreign.is_some() {
                continue;
            }
            for part in saved_parts(c) {
                if !retagged(c, &part) {
                    continue;
                }
                let version = (input.persist)(&part.local_id);
                let carried = upgrade::niche_carries(c, &part, input.ledger, version);
                if !carried.is_empty() {
                    niche_carries.entry(ci).or_default().extend(carried);
                }
            }
        }
        Carried {
            player_frame: input.ledger.newest(tasks::PLAYER_FRAME_ROW).is_some(),
            niche_carries,
        }
    }
}

impl Backend {
    /// Manifold's backend, when `backend` is it.
    pub fn of(backend: &dyn HostBackend) -> Option<&Backend> {
        backend.as_any().downcast_ref::<Backend>()
    }
}

impl HostBackend for Backend {
    fn id(&self) -> &str {
        "manifold"
    }

    fn bundle(&self) -> &HostBundle {
        &self.bundle
    }

    fn prelude(&self) -> HostPrelude {
        self.prelude.clone()
    }

    fn prelude_source(&self) -> PreludeSource {
        PreludeSource {
            name: PRELUDE_NAME.into(),
            text: bindings::prelude_text(&self.hooks.fail_codes),
        }
    }

    fn debug_section(&self) -> &str {
        crate::DEBUG_SECTION
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn new_memory(&self) -> HostMemory {
        Box::new(Vec::<screens::Shown>::new())
    }

    fn saved_parts(&self, holder: &ComponentSig) -> Vec<SavedPart> {
        saved_parts(holder)
            .into_iter()
            .map(|p| SavedPart {
                local_id: p.local_id,
                settings: p.settings,
                members: p.vars,
            })
            .collect()
    }

    fn part_kinds(
        &self,
        holder: &ComponentSig,
        part: &SavedPart,
        prelude: &HostPrelude,
    ) -> PartKinds {
        let Some(part) = saved_parts(holder)
            .into_iter()
            .find(|p| p.local_id == part.local_id)
        else {
            return PartKinds {
                kinds: Vec::new(),
                kindless: patina_backend::KindlessRow::Adopt,
            };
        };
        // What the engine is told of the part: the declared kinds, from the
        // function the declarations are encoded from (call H).
        let schema = decls::part_schema(
            holder,
            &part,
            prelude,
            &self.resolved.asset_registries,
            decls::component_words(&self.bundle),
        );
        let kinds: Vec<String> = schema
            .iter()
            .map(|(_, kind)| package::kind_text(kind))
            .collect();
        let column = patina_backend::ledger::kinds_column(&kinds);
        PartKinds {
            kindless: package::kindless(&column, retagged(holder, &part)),
            kinds,
        }
    }

    fn calls_in_read(&self) -> bool {
        self.resolved.calls_in_read
    }

    fn held_without_asking(&self, manifest: &str) -> &[&str] {
        package::held_without_asking(manifest)
    }

    fn block_state_node(&self) -> &str {
        crate::blocks::BUILD_STATE
    }

    fn check_screens(&self, cx: &ScreensIn<'_>, memory: &mut HostMemory) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let scripts = |file: &str| cx.scripts.get(file).map(String::as_str);
        // Screens bind only real, synced state.
        for (path, text) in cx.screens {
            out.extend(screens::check(
                path,
                text,
                cx.key_ns,
                cx.components,
                &scripts,
            ));
        }
        // Both ways [C5]: a var the last build's screens showed, taken away or made
        // no longer `sync` since (in `patina watch` and the studio, which hold the
        // last build), is the script's error too, at its component or its var.
        if !memory.is::<Vec<screens::Shown>>() {
            *memory = self.new_memory();
        }
        let Some(was) = memory.downcast_mut::<Vec<screens::Shown>>() else {
            return out;
        };
        let screen_text = |file: &str| cx.screens.get(file).map(String::as_str);
        let (said, standing) = screens::gone(was, cx.key_ns, cx.components, &screen_text, &scripts);
        out.extend(said);
        // What the next build holds to: what this one's screens show, and the vars
        // still in error, until they are back or no screen binds them.
        *was = cx
            .screens
            .iter()
            .flat_map(|(path, text)| screens::shown(path, text, cx.key_ns, cx.components))
            .chain(standing)
            .collect();
        out
    }

    fn fill_names(&self, names: &mut Names, cx: &NamesIn<'_>) {
        // The asset settings the backend keeps as their dense ids until code reads
        // one (criterion 4's C05).
        names.kept_assets = self.kept_asset_types();
        // Where each component's state is kept, when the host wakes a paused call
        // on a change to a part: a `wait until` that reads only that state is
        // rechecked only when it changes [I5]. Without it, every tick, as before.
        if self.resolved.task_watch_same_tick {
            names.watch_parts = decls::watch_parts(cx.key_ns, cx.components);
        }
        // Text for each reader: a text value is the engine's message, its key and
        // arguments, translated on the reader's machine [C11; screens-text-1].
        names.text = self.text_form(cx.mod_id);
    }

    fn data_files(&self) -> Option<&dyn DataFiles> {
        Some(&ManifoldDataFiles)
    }

    fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        Backend::link(self, input)
    }

    fn record_release(&self, linked: &Linked, ledger: &mut ShapeLedger) {
        // A release that keeps the run's player at a paused task's bottom says so
        // in the ledger: every later release keeps reading it there [B6; the
        // owner's Q36, 2026-12-05].
        if linked.manifold().player_frame {
            // It records a mark, which has no other version to clash with.
            let _ = ledger.record(tasks::PLAYER_FRAME_ROW, "frame", "-");
        }
    }
}

/// Manifold's data files, as the language server reads them: screen files
/// (`assets/ui/**/*.ui.ron`) and archetypes, both RON.
pub struct ManifoldDataFiles;

impl DataFiles for ManifoldDataFiles {
    fn screen_bindings(&self, text: &str) -> Vec<(String, TextRange)> {
        screens::bound_paths(text)
    }

    fn screen_subject(&self, text: &str) -> Option<(String, TextRange)> {
        screens::block_subject(text)
    }

    fn archetype_keys(&self, text: &str) -> Vec<Written> {
        let toks = ron::tokens(text);
        ron::component_keys(&toks)
            .into_iter()
            .map(|t| Written {
                text: t.text().unwrap_or_default().to_string(),
                start: t.start,
                end: t.end,
            })
            .collect()
    }

    fn archetype_fields(&self, text: &str) -> Vec<(String, Written)> {
        let toks = ron::tokens(text);
        ron::component_fields(&toks)
            .into_iter()
            .map(|(key, t)| {
                let name = match &t.tok {
                    ron::Tok::Ident(n) => n.clone(),
                    _ => t.text().unwrap_or_default().to_string(),
                };
                let written = Written {
                    text: name,
                    start: t.start,
                    end: t.end,
                };
                (key.to_string(), written)
            })
            .collect()
    }
}
