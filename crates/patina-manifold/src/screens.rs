//! Screens and HUD layers checked against the scripts (decisions, "Networking and
//! UI"; screens-from-scripts §1.5): a binding that names this mod's component and var
//! must name a real one, and only `sync` state reaches a screen.
//!
//! The binding grammar is the engine's (`[subject "/"] component ("." field)*`, and
//! `all(<component>, …)` list sources); this check reads the paths a `.ui.ron` file
//! binds (`Bind("…")`, `binding: "…"`, `source: "…"`) and looks at those in the mod's
//! own namespace. The engine's `check_path` stays the authority for everything else.

use patina_sema::{Audience, ComponentSig, Diagnostic, Edit};
use patina_syntax::TextRange;

use crate::decls::snake;

/// Every bound path in a screen file: its text and its range (inside the quotes).
/// The file is read as RON ([`crate::ron`]): `Bind("…")`, `binding: "…"` and
/// `source: "…"` with any spacing, and never inside a comment or a string.
pub fn bound_paths(text: &str) -> Vec<(String, TextRange)> {
    let toks = crate::ron::tokens(text);
    let mut out: Vec<(String, TextRange)> = Vec::new();
    let mut take = |t: &crate::ron::Token| {
        if let Some(path) = t.text() {
            out.push((
                path.to_string(),
                TextRange::new(t.start as u32, t.end as u32),
            ));
        }
    };
    for w in toks.windows(3) {
        let bind = w[0].ident("Bind") && w[1].punct('(');
        let field = (w[0].ident("binding") || w[0].ident("source")) && w[1].punct(':');
        if bind || field {
            take(&w[2]);
        }
    }
    out.sort_by_key(|(_, r)| r.start);
    out
}

/// Where `sync ` goes in the declaration of the var named at `name` in `script`: the
/// start of its `var` keyword.
fn var_keyword(script: &str, name: TextRange) -> Option<u32> {
    let before = script
        .get(..name.start as usize)?
        .trim_end_matches([' ', '\t']);
    let at = before.strip_suffix("var")?.len();
    // `var` as a word of its own, not the end of another.
    let whole = before[..at]
        .chars()
        .next_back()
        .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
    whole.then_some(at as u32)
}

/// Check `text` (the file `path`) against `components` of mod `mod_id`. `scripts`
/// gives a script's text by its path in the mod: a fix that adds `sync` edits the
/// var's declaration there [C5].
pub fn check<'t>(
    path: &str,
    text: &str,
    mod_id: &str,
    components: &[ComponentSig],
    scripts: &dyn Fn(&str) -> Option<&'t str>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let prefix = format!("{mod_id}:");
    for (bound, range) in bound_paths(text) {
        // `all(game:score, by: …)`: the component must exist.
        let (component_path, list) = match bound.strip_prefix("all(") {
            Some(rest) => (
                rest.split([',', ')'])
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                true,
            ),
            None => (bound.clone(), false),
        };
        let after_subject = component_path.rsplit('/').next().unwrap_or(&component_path);
        let Some(local) = after_subject.strip_prefix(&prefix) else {
            continue;
        };
        let mut chain = local.split('.');
        let comp = chain.next().unwrap_or("");
        let var = chain.next();
        let Some(c) = components
            .iter()
            .find(|c| c.is_component() && snake(&c.name) == comp)
        else {
            out.push(
                Diagnostic::error(
                    "P0601",
                    range,
                    format!("`{mod_id}` has no component `{comp}`"),
                )
                .help(format!(
                    "components of this mod: {}",
                    components
                        .iter()
                        .map(|c| snake(&c.name))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
                .in_file(path),
            );
            continue;
        };
        if list {
            continue;
        }
        let Some(var) = var else { continue };
        match c.var(var) {
            None => out.push(
                Diagnostic::error("P0602", range, format!("`{}` has no var `{var}`", c.name))
                    .in_file(path),
            ),
            Some((_, v)) if v.audience == Audience::Server => {
                let mut d = Diagnostic::error(
                    "P0603",
                    range,
                    format!("`{}.{var}` isn't `sync`, so no screen can show it", c.name),
                )
                .help("only synced state reaches players' screens: add `sync` to the var")
                .in_file(path);
                // The quick fix adds `sync` in the script [C5].
                if let Some(at) = scripts(&c.file).and_then(|t| var_keyword(t, v.name_range)) {
                    d = d.fix_edits(
                        format!("Add `sync` to `{}.{var}`", c.name),
                        vec![Edit {
                            range: TextRange::empty(at),
                            insert: "sync ".into(),
                            file: Some(c.file.clone()),
                        }],
                    );
                }
                out.push(d);
            }
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use patina_sema::{Const, Ty, VarSig};

    fn counter(audience: Audience) -> ComponentSig {
        ComponentSig {
            name: "Counter".into(),
            name_range: TextRange::default(),
            file: "scripts/counter.pta".into(),
            vars: vec![VarSig {
                name: "clicks".into(),
                name_range: TextRange::default(),
                ty: Ty::Int,
                audience,
                init: Const::Int(0),
                was: vec![],
                public: false,
            }],
            settings: vec![],
            needs: vec![],
            events: vec![],
            fns: vec![],
            handlers: vec![],
            upgrade: None,
            holder: Default::default(),
            client: None,
            offers: vec![],
            block: None,
            brains: vec![],
            hooks: vec![],
            brain_events: vec![],
            public: false,
            foreign: None,
            gizmo_for: None,
        }
    }

    const HUD: &str = r#"ForEach(binding: "all(patina-counter:counter, first: 1)", item_var: "e",
        template: Label(text: Bind("e/patina-counter:counter.clicks")))"#;

    #[test]
    fn a_synced_var_binds() {
        assert!(
            check(
                "ui.ron",
                HUD,
                "patina-counter",
                &[counter(Audience::Public)],
                &|_| None
            )
            .is_empty()
        );
    }

    #[test]
    fn an_unsynced_var_cannot_be_shown() {
        const SCRIPT: &str = "component Counter {\n    var clicks: int = 0\n}\n";
        let mut c = counter(Audience::Server);
        c.vars[0].name_range = TextRange::new(28, 34);
        let d = check("ui.ron", HUD, "patina-counter", &[c], &|f| {
            (f == "scripts/counter.pta").then_some(SCRIPT)
        });
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].code, "P0603");
        assert_eq!(
            &HUD[d[0].range.start as usize..d[0].range.end as usize],
            "e/patina-counter:counter.clicks"
        );
        // Its fix adds `sync` to the var, in the script [C5].
        let edit = &d[0].fixes[0].edits[0];
        assert_eq!(edit.file.as_deref(), Some("scripts/counter.pta"));
        let mut fixed = SCRIPT.to_string();
        fixed.insert_str(edit.range.start as usize, &edit.insert);
        assert!(fixed.contains("    sync var clicks: int = 0\n"), "{fixed}");
    }

    #[test]
    fn a_misnamed_var_is_an_error_in_the_screen() {
        let d = check(
            "ui.ron",
            &HUD.replace(".clicks", ".clocks"),
            "patina-counter",
            &[counter(Audience::Public)],
            &|_| None,
        );
        assert_eq!(d[0].code, "P0602");
    }
}
