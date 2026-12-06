//! Each body checked against what it does and what the functions it calls do: the
//! rules of the module docs, said where the code breaks them, and the effects a
//! predicted handler makes.

use crate::kinds::ManifoldKinds;
use std::collections::BTreeMap;

use patina_syntax::{LineIndex, TextRange};

use patina_sema::diag::Diagnostic;
use patina_sema::dialect::{EffectSite, HandlerEffects};
use patina_sema::prelude::Predicted;

use super::walk::{Op, Pass, Walk, Whose, passed};
use super::{BodyIn, CURRENT, Summary, Which, a_kind, var_field};

/// The diagnostics of every body and the effects of each predicted handler.
pub(super) fn check(
    pass: &Pass<'_>,
    bodies: &[BodyIn<'_>],
    summaries: &BTreeMap<(usize, usize), Summary>,
    texts: &BTreeMap<String, String>,
) -> (Vec<Diagnostic>, Vec<HandlerEffects>) {
    let components = pass.components;
    let prelude = pass.prelude;
    let mod_id = pass.mod_id;
    let mut diags = Vec::new();
    let line_of = |file: &str, r: TextRange| -> u32 {
        texts
            .get(file)
            .map_or(0, |t| LineIndex::new(t).line_col(r.start).line)
    };
    // A host function's name within its call: `tell` in `world.tell("Hi")`.
    let name_in = |file: &str, at: TextRange, name: &str| -> TextRange {
        let Some(text) = texts.get(file) else {
            return at;
        };
        let Some(call) = text.get(at.start as usize..at.end as usize) else {
            return at;
        };
        let found = call
            .match_indices(name)
            .filter(|(i, _)| {
                let before = call[..*i].chars().last();
                let after = call[i + name.len()..].chars().next();
                !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
            .map(|(i, _)| i)
            .last();
        match found {
            Some(i) => TextRange::new(at.start + i as u32, at.start + (i + name.len()) as u32),
            None => at,
        }
    };
    let wrap = |file: &str, stmt: TextRange| -> Option<String> {
        let text = texts.get(file)?;
        let s = text.get(stmt.start as usize..stmt.end as usize)?;
        Some(format!("server {{ {s} }}"))
    };

    let mut effects = Vec::new();
    for b in bodies {
        let comp = &components[b.component];
        CURRENT.with(|c| c.set(b.component));
        let predicted = match b.which {
            Which::Handler(hi) => comp.handlers[hi].predicted.is_some(),
            _ => false,
        };
        let mut sites: Vec<EffectSite> = Vec::new();
        let mut out: Vec<Diagnostic> = Vec::new();
        {
            let file = b.file;
            let mut found = |op: Op, at: TextRange, in_server: bool, stmt: TextRange| {
                // The press's aim is the presser's own: it is read as `entity.aim`,
                // in any body. On anything else it would still trace from the
                // presser's eye.
                if let Op::Aim(Whose::Param(_) | Whose::Other) = op {
                    out.push(
                        Diagnostic::error(
                            "P0842",
                            at,
                            "`aim` is the presser's own: read it as `entity.aim`; on anything else it would still trace from the presser's eye",
                        )
                        .help("A predicted handler's `entity` is the body that pressed; pass a hit entity on with `hit.entity` instead."),
                    );
                    return;
                }
                if !predicted {
                    // Outside predicted handlers the press's aim is refused: read
                    // here, or by a function called here.
                    if matches!(b.which, Which::Handler(_) | Which::Other) {
                        match &op {
                            // A tag is changed only through a press's reaction
                            // [P3; tags-and-cues]. Client code's is P0854.
                            Op::TagWrite { name, .. } if comp.client.is_none() => out.push(
                                Diagnostic::error(
                                    "P0825",
                                    at,
                                    format!(
                                        "`{name}` changes a tag through a press's reaction: only predicted code changes one, on its own body"
                                    ),
                                )
                                .help("change it in `predicted on press`, on `entity`, where both machines change it alike; the engine has no other way to change a tag"),
                            ),
                            Op::Aim(_) => out.push(
                                Diagnostic::error(
                                    "P0842",
                                    at,
                                    "`aim` is a press's aim: only a predicted handler has one",
                                )
                                .help("read it in `predicted on press`, where both machines cast the same ray"),
                            ),
                            Op::Call(c, f, _) => {
                                if let Some(u) = summaries
                                    .get(&(*c as usize, *f))
                                    .and_then(|s| s.aims.as_ref())
                                {
                                    let callee = &components[*c as usize].fns[*f];
                                    let line = line_of(&u.file, u.range);
                                    out.push(
                                        Diagnostic::error(
                                            "P0842",
                                            at,
                                            format!(
                                                "`{}` {} ({} line {line}), a press's aim: only a predicted handler has one",
                                                callee.name, u.what, u.file
                                            ),
                                        )
                                        .help("call it from `predicted on press`, where both machines cast the same ray"),
                                    );
                                }
                            }
                            _ => {}
                        }
                    }
                    return;
                }
                let wrap_fix = |d: Diagnostic| match wrap(file, stmt) {
                    Some(text) => d.fix("Wrap in server { }", stmt, text),
                    None => d,
                };
                match op {
                    Op::ReadPlain(i) if !in_server => {
                        let v = &comp.vars[i];
                        out.push(
                            Diagnostic::error(
                                "P0832",
                                at,
                                format!(
                                    "`{}` is a plain `var`, which only the server has, so predicted code can't read it",
                                    v.name
                                ),
                            )
                            .label(v.name_range, "the var")
                            .help("Make it `sync var` so the player's machine has it too, or read it inside `server { }`."),
                        );
                    }
                    // A tag changes through the press's reaction: on the presser's
                    // own body, where both machines change it [P3; tags-and-cues].
                    Op::TagWrite {
                        name, own: false, ..
                    } => out.push(
                        Diagnostic::error(
                            "P0825",
                            at,
                            format!(
                                "`{name}` changes a tag only on the player's own body (`entity`): the engine changes a tag through the press's reaction, even in `server {{ }}`"
                            ),
                        )
                        .help("change the presser's own tags here; another entity's tags can't be changed by a script"),
                    ),
                    Op::TagWrite { name, .. } if in_server => out.push(
                        Diagnostic::error(
                            "P0826",
                            at,
                            format!(
                                "`{name}` in `server {{ }}` would change the tag on the server only, and the player's machine skips the block, so the two machines would disagree"
                            ),
                        )
                        .help("Change it outside `server { }`, where both machines run the same code."),
                    ),
                    Op::TagWrite { key: Some(key), .. } => sites.push(EffectSite {
                        kind: 2,
                        key,
                        field: 0,
                        file: file.to_string(),
                        range: at,
                    }),
                    Op::TagWrite { .. } => {}
                    Op::PassesHit if !in_server => {
                        out.push(
                            Diagnostic::error(
                                "P0847",
                                at,
                                "the entity the aim hit is a different number on each machine, so predicted code can only test for it here",
                            )
                            .help("Use it inside `server { }`, where it is the server's own."),
                        );
                    }
                    Op::ReadServerSetting(i, kind) if !in_server => {
                        let s = &comp.settings[i];
                        out.push(
                            Diagnostic::error(
                                "P0846",
                                at,
                                format!(
                                    "`{}` names {}, which only the server knows, so predicted code can't read it here",
                                    s.name,
                                    a_kind(&kind)
                                ),
                            )
                            .label(s.name_range, "the setting")
                            .help("Read it inside `server { }`."),
                        );
                    }
                    Op::WritePlain(i) if !in_server => {
                        let v = &comp.vars[i];
                        out.push(wrap_fix(
                            Diagnostic::error(
                                "P0833",
                                at,
                                format!(
                                    "predicted code can't change `{}`: it's a plain `var`, which only the server has",
                                    v.name
                                ),
                            )
                            .help("Change it inside `server { }`, which runs only on the server."),
                        ));
                    }
                    Op::WriteSynced(i) if in_server => {
                        let v = &comp.vars[i];
                        out.push(
                            Diagnostic::error(
                                "P0834",
                                at,
                                format!(
                                    "`{}` is synced, and the player's machine skips `server {{ }}`, so the two machines would disagree about it",
                                    v.name
                                ),
                            )
                            .help("Change it outside `server { }`, where both machines run the same code."),
                        );
                    }
                    // An item's synced var is its stack's state: predicted code changes
                    // the presser's own on both machines, the reaction's write
                    // [items-1, R12.4]. The journals name it in words, so no site.
                    Op::WriteSynced(_) if comp.is_item() => {}
                    Op::WriteSynced(i) => {
                        let (key, field) = var_field(prelude.key_ns(mod_id), comp, i);
                        sites.push(EffectSite {
                            kind: 0,
                            key,
                            field,
                            file: file.to_string(),
                            range: at,
                        });
                    }
                    Op::Host {
                        name,
                        class,
                        target,
                        key,
                    } if !in_server => {
                        if let Some((kind, key, field)) =
                            pass.host_effect(target.as_deref(), key.as_deref())
                        {
                            sites.push(EffectSite {
                                kind,
                                key,
                                field,
                                file: file.to_string(),
                                range: at,
                            });
                        }
                        if class == Predicted::Server {
                            // Designed (examples/scripts/08-grapple/mistakes/q1): at
                            // the function's name.
                            out.push(wrap_fix(
                                Diagnostic::error(
                                    "P0835",
                                    name_in(file, at, &name),
                                    format!(
                                        "`{name}` only happens on the server, and this handler is `predicted`: it also runs on the player's machine."
                                    ),
                                )
                                .help("Wrap it in `server { }`, so the player's machine skips it and the server does it once."),
                            ));
                        }
                    }
                    Op::Remote(f) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0836",
                            at,
                            format!(
                                "`{f}` runs on another entity, which only the server may change, so in predicted code it goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine predicts only its own body."),
                    )),
                    Op::HostOther(f) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0845",
                            at,
                            format!(
                                "`{f}` is predicted only on the player's own body (`entity`), so on another entity it goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine predicts its own body; what happens to anyone else is the server's to say."),
                    )),
                    Op::WithOther(c) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0845",
                            at,
                            format!(
                                "whether another entity has {c} is known only on the server, so in predicted code this `if let` goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine has its own body's components; anyone else's are the server's to read."),
                    )),
                    Op::Emit(e) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0837",
                            at,
                            format!("`emit {e}` runs handlers on the server, so in predicted code it goes in `server {{ }}`"),
                        ),
                    )),
                    Op::Start if !in_server => out.push(wrap_fix(Diagnostic::error(
                        "P0837",
                        at,
                        "a task runs on the server, so in predicted code `start` goes in `server { }`",
                    ))),
                    // The player's machine has what it can see, not the world.
                    Op::Query if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0848",
                            at,
                            "`world.all` asks the server's world, so in predicted code it goes in `server { }`",
                        )
                        .help("The player's machine has only what it can see."),
                    )),
                    // Whether a mod loaded is the engine's answer to the server
                    // (`calls.is-loaded`, E2): the player's machine isn't asked.
                    Op::ModLoaded(id) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0835",
                            at,
                            format!(
                                "`if mod` asks the engine whether `{id}` loaded, which only the server answers, so in predicted code it goes in `server {{ }}`"
                            ),
                        )
                        .help("Wrap it in `server { }`, so the player's machine skips it and the server runs it once."),
                    )),
                    // A thing may be another mod's, and the engine gives a predicted
                    // run only the presser's own components: outside `server { }`
                    // it is the server's to call. Inside, code has a server
                    // handler's powers [P3; the owner's decision, 2026-12-04].
                    Op::Trait(f) if !in_server => out.push(wrap_fix(
                        Diagnostic::error(
                            "P0849",
                            at,
                            format!(
                                "`{f}` is called through a trait, and the thing may be another mod's, which only the server has: in predicted code it goes in `server {{ }}`"
                            ),
                        )
                        .help("The player's machine predicts only its own body's components; inside `server { }` the call is the server's."),
                    )),
                    Op::Amount if !in_server => out.push(wrap_fix(Diagnostic::error(
                        "P0837",
                        at,
                        "amounts move only on the server, so in predicted code this goes in `server { }`",
                    ))),
                    // A wait in a predicted handler is the checker's (P0838).
                    Op::Call(c, f, passes) if !in_server => {
                        let callee = &components[c as usize].fns[f];
                        let s = summaries.get(&(c as usize, f));
                        // A function that asks the reaction for something on one
                        // of its parameters asks it of what is passed there.
                        let on_other = s.is_some_and(|s| {
                            s.on_params
                                .iter()
                                .any(|i| passes.get(*i).is_none_or(|w| *w != Whose::Own))
                        });
                        if on_other {
                            out.push(wrap_fix(
                                Diagnostic::error(
                                    "P0845",
                                    at,
                                    format!(
                                        "`{}` is predicted only on the player's own body (`entity`), so on another entity it goes in `server {{ }}`",
                                        callee.name
                                    ),
                                )
                                .help("The player's machine predicts its own body; what happens to anyone else is the server's to say."),
                            ));
                        }
                        if let Some(u) = s.and_then(|s| s.unsafe_.as_ref()) {
                            let line = line_of(&u.file, u.range);
                            out.push(wrap_fix(
                                Diagnostic::error(
                                    "P0841",
                                    at,
                                    format!(
                                        "`{}` can't run in predicted code: it {} ({} line {line})",
                                        callee.name, u.what, u.file
                                    ),
                                )
                                .help("Call it inside `server { }`, or make it read and change only what the player's machine has."),
                            ));
                        }
                        // Its effects are made here, as far as a creator reads it.
                        for (kind, key, field) in s.map(|s| s.effects.clone()).unwrap_or_default() {
                            sites.push(EffectSite {
                                kind,
                                key,
                                field,
                                file: file.to_string(),
                                range: at,
                            });
                        }
                    }
                    // Inside `server { }`: a function that changes a synced var
                    // changes it on the server alone, as a write in the block
                    // itself would.
                    Op::Call(c, f, _) => {
                        let callee = &components[c as usize].fns[f];
                        // A call through a trait is the server's here, as in a
                        // server handler [the owner's decision, 2026-12-04].
                        if let Some(u) = summaries
                            .get(&(c as usize, f))
                            .and_then(|s| s.synced.as_ref())
                        {
                            let line = line_of(&u.file, u.range);
                            out.push(
                                Diagnostic::error(
                                    "P0834",
                                    at,
                                    format!(
                                        "`{}` {}, and the player's machine skips `server {{ }}`, so the two machines would disagree about it ({} line {line})",
                                        callee.name, u.what, u.file
                                    ),
                                )
                                .help("Call it outside `server { }`, where both machines run the same code."),
                            );
                        }
                    }
                    Op::SetOuter(id) => {
                        let name = b.body.local(id).name.clone();
                        out.push(
                            Diagnostic::error(
                                "P0843",
                                at,
                                format!(
                                    "`{name}` is set inside `server {{ }}`, which the player's machine skips, so after the block the two machines would disagree about it"
                                ),
                            )
                            .help("Declare it inside the block, or set it outside."),
                        );
                    }
                    _ => {}
                }
            };
            let mut w = Walk {
                params: passed(b),
                under_with: false,
                in_server: false,
                stmt: b.body.range,
                server_locals: Vec::new(),
                hit_locals: Vec::new(),
                found: &mut found,
            };
            pass.walk_stmts(&mut w, &b.body.stmts, true);
        }
        diags.extend(out.into_iter().map(|d| d.in_file(b.file)));
        if let (true, Which::Handler(hi)) = (predicted, b.which) {
            effects.push(HandlerEffects {
                component: b.component,
                handler: hi,
                name: comp.handlers[hi].display_name(&comp.name),
                sites,
            });
        }
    }
    (diags, effects)
}
