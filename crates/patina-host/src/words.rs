//! Who owns a word: the core's lists against a host's profile, and a profile built
//! from several sources.
//!
//! Patina lets a host declare words (kinds, modifiers, contexts, triggers). The core
//! keeps three lists of its own ([`patina_syntax::words`]): its keywords, its words by
//! position, and the words it may take later. A profile may declare **no word on any of
//! them**; loading one that does is an error that names the word and the list
//! ([`declared_core_words`], called by [`SurfaceProfile::from_json`]). So the core can
//! grow without breaking a host, and a host can't shadow a word scripts rely on.
//!
//! A host may build its profile from several sources: a Bevy app's plug-ins, say, each
//! declaring the words of its own systems. [`merge`] joins them. Two sources that
//! declare one word identically agree, and the word is declared once. Two that declare
//! it differently are an error that names both sources: no word is silently shadowed.
//!
//! A side's key (`"sides": { "server": … }`) is the profile's own name for the side,
//! which a modifier or a context names; it is never written in a script, so the core's
//! lists don't apply to it. Every other table's keys are words scripts write.

use std::collections::BTreeMap;

use patina_syntax::words::core_list;

use crate::lowering::{LoweringSurface, ToolTypes};
use crate::surface::{SurfaceProfile, TypeSurface};

/// The words a profile declares that scripts write, each with the table it is in.
fn script_words(p: &SurfaceProfile) -> Vec<(&str, &'static str)> {
    let mut out: Vec<(&str, &'static str)> = Vec::new();
    out.extend(p.kinds.keys().map(|w| (w.as_str(), "kind")));
    out.extend(p.modifiers.keys().map(|w| (w.as_str(), "modifier")));
    out.extend(p.contexts.keys().map(|w| (w.as_str(), "context")));
    out.extend(
        p.trigger_families
            .keys()
            .map(|w| (w.as_str(), "trigger family")),
    );
    out.extend(
        p.trigger_options
            .keys()
            .map(|w| (w.as_str(), "trigger option")),
    );
    out.extend(p.var_clauses.keys().map(|w| (w.as_str(), "var clause")));
    out.extend(p.handler_forms.keys().map(|w| (w.as_str(), "handler form")));
    out.extend(
        p.types
            .reprs
            .keys()
            .map(|w| (w.as_str(), "type representation")),
    );
    out.extend(p.types.units.keys().map(|w| (w.as_str(), "unit")));
    out.extend(p.reserved.iter().map(|w| (w.as_str(), "reserved word")));
    out
}

/// The first word `p` declares that is on one of the core's lists, as the error a
/// load gives: the word, the table it is in, and the list.
pub fn declared_core_words(p: &SurfaceProfile) -> Result<(), String> {
    for (word, table) in script_words(p) {
        if let Some(list) = core_list(word) {
            return Err(format!(
                "surface: the {table} `{word}` is on {}, which a host may not declare",
                list.describe()
            ));
        }
    }
    Ok(())
}

/// One table of a profile, as [`merge`] joins it: each word with its declaration and
/// the source that declared it first.
struct Table<'s, T> {
    what: &'static str,
    entries: BTreeMap<String, (T, &'s str)>,
}

impl<'s, T: Clone + PartialEq> Table<'s, T> {
    fn new(what: &'static str) -> Self {
        Table {
            what,
            entries: BTreeMap::new(),
        }
    }

    /// Add `source`'s declarations: one the table has must be the same.
    fn add(&mut self, source: &'s str, decls: &BTreeMap<String, T>) -> Result<(), String> {
        for (word, decl) in decls {
            match self.entries.get(word) {
                Some((have, _)) if have == decl => {}
                Some((_, first)) => {
                    return Err(format!(
                        "surface: `{word}` is declared as a {} by `{first}` and differently by `{source}`",
                        self.what
                    ));
                }
                None => {
                    self.entries.insert(word.clone(), (decl.clone(), source));
                }
            }
        }
        Ok(())
    }

    fn done(self) -> BTreeMap<String, T> {
        self.entries.into_iter().map(|(w, (d, _))| (w, d)).collect()
    }
}

/// One profile made of several sources, each named as a message should name it (a
/// plug-in, a file). Identical declarations of a word merge; different ones are an
/// error that names both sources. Reserved words, scope words and crossing handles are the union. The result is checked
/// as one profile is, so a word declared as a kind by one source and as a modifier by
/// another is refused too.
pub fn merge<'s>(
    sources: impl IntoIterator<Item = (&'s str, &'s SurfaceProfile)>,
) -> Result<SurfaceProfile, String> {
    let mut kinds = Table::new("kind");
    let mut modifiers = Table::new("modifier");
    let mut sides = Table::new("side");
    let mut contexts = Table::new("context");
    let mut families = Table::new("trigger family");
    let mut options = Table::new("trigger option");
    let mut clauses = Table::new("var clause");
    let mut forms = Table::new("handler form");
    let mut reprs = Table::new("type representation");
    let mut handles = Table::new("handle type");
    let mut aliases = Table::new("handle alias");
    let mut units = Table::new("unit");
    let mut words = Table::new("message word");
    let mut lowered = Table::new("member's lowering");
    let mut marks = Table::new("surface mark");
    let mut events = Table::new("host event");
    let mut written = Table::new("member's written name");
    let mut groups = Table::new("group kind");
    let mut traits = Table::new("host trait");
    let mut type_roles = Table::new("type role");
    let mut global_roles = Table::new("global role");
    let mut part_waits = Table::new("part wait");
    let mut event_roles = Table::new("event role");
    let mut asset_roles = Table::new("asset role");
    let mut saved_kinds = Table::new("saved kind role");
    let mut script: Option<(crate::types::ScriptDecl, &str)> = None;
    let mut tool: Option<(ToolTypes, &str)> = None;
    let mut clock: Option<(String, &str)> = None;
    let mut narrow: Option<(String, &str)> = None;
    let mut reserved: Vec<String> = Vec::new();
    let mut host_forms: Vec<String> = Vec::new();
    let mut scopes: Vec<String> = Vec::new();
    let mut crossing = std::collections::BTreeSet::new();
    let mut type_calls = std::collections::BTreeSet::new();
    let mut lasting = BTreeMap::new();
    for (source, p) in sources {
        // Taken apart whole, so a table added to the profile stops this compiling
        // until it is joined here.
        let SurfaceProfile {
            kinds: k,
            modifiers: m,
            sides: sd,
            contexts: c,
            trigger_families: tf,
            trigger_options: to,
            var_clauses: vc,
            handler_forms: hf,
            types,
            reserved: r,
            words: w,
            host_forms: hf2,
            lowering,
            marks: mk,
            events: ev,
            written_as: wa,
            groups: gr,
            scopes: sc,
            globals: gl,
            part_waits: pw,
            event_roles: er,
            asset_roles: ar,
            saved_kinds: sk,
        } = p;
        let TypeSurface {
            reprs: rp,
            handles: hd,
            aliases: al,
            clock: ck,
            narrow: nw,
            units: un,
            crossing: cr,
            type_calls: tc,
            lasting: ls,
            traits: tr,
            script: st,
            roles: ro,
        } = types;
        kinds.add(source, k)?;
        modifiers.add(source, m)?;
        sides.add(source, sd)?;
        contexts.add(source, c)?;
        families.add(source, tf)?;
        options.add(source, to)?;
        clauses.add(source, vc)?;
        forms.add(source, hf)?;
        reprs.add(source, rp)?;
        handles.add(source, hd)?;
        aliases.add(source, al)?;
        units.add(source, un)?;
        words.add(source, w)?;
        marks.add(source, mk)?;
        events.add(source, ev)?;
        written.add(source, wa)?;
        groups.add(source, gr)?;
        traits.add(source, tr)?;
        type_roles.add(source, ro)?;
        global_roles.add(source, gl)?;
        part_waits.add(source, pw)?;
        event_roles.add(source, er)?;
        asset_roles.add(source, ar)?;
        saved_kinds.add(source, sk)?;
        let LoweringSurface {
            members: lm,
            tool: lt,
        } = lowering;
        lowered.add(source, lm)?;
        if *lt != ToolTypes::default() {
            match &tool {
                Some((have, _)) if have == lt => {}
                Some((_, first)) => {
                    return Err(format!(
                        "surface: the tool's types are declared by `{first}` and differently by `{source}`"
                    ));
                }
                None => tool = Some((lt.clone(), source)),
            }
        }
        if let Some(c) = ck {
            match &clock {
                Some((have, _)) if have == c => {}
                Some((have, first)) => {
                    return Err(format!(
                        "surface: the clock literal's type is `{have}` by `{first}` and `{c}` by `{source}`"
                    ));
                }
                None => clock = Some((c.clone(), source)),
            }
        }
        if let Some(sd) = st {
            match &script {
                Some((have, _)) if have == sd => {}
                Some((have, first)) => {
                    return Err(format!(
                        "surface: the data's function type is `{}` by `{first}` and `{}` by `{source}`",
                        have.name, sd.name
                    ));
                }
                None => script = Some((sd.clone(), source)),
            }
        }
        if let Some(n) = nw {
            match &narrow {
                Some((have, _)) if have == n => {}
                Some((have, first)) => {
                    return Err(format!(
                        "surface: the narrowing entry is `{have}` by `{first}` and `{n}` by `{source}`"
                    ));
                }
                None => narrow = Some((n.clone(), source)),
            }
        }
        for word in r {
            if !reserved.contains(word) {
                reserved.push(word.clone());
            }
        }
        for word in sc {
            if !scopes.contains(word) {
                scopes.push(word.clone());
            }
        }
        crossing.extend(cr.iter().cloned());
        type_calls.extend(tc.iter().cloned());
        lasting.extend(ls.iter().map(|(k, v)| (k.clone(), *v)));
        for target in hf2 {
            if !host_forms.contains(target) {
                host_forms.push(target.clone());
            }
        }
    }
    let mut out = SurfaceProfile {
        kinds: kinds.done(),
        modifiers: modifiers.done(),
        sides: sides.done(),
        contexts: contexts.done(),
        trigger_families: families.done(),
        trigger_options: options.done(),
        var_clauses: clauses.done(),
        handler_forms: forms.done(),
        reserved,
        words: words.done(),
        host_forms,
        marks: marks.done(),
        events: events.done(),
        written_as: written.done(),
        groups: groups.done(),
        scopes,
        ..SurfaceProfile::default()
    };
    out.types.reprs = reprs.done();
    out.types.handles = handles.done();
    out.types.aliases = aliases.done();
    out.types.units = units.done();
    out.types.clock = clock.map(|(c, _)| c);
    out.types.narrow = narrow.map(|(n, _)| n);
    out.types.crossing = crossing;
    out.types.type_calls = type_calls;
    out.types.lasting = lasting;
    out.types.traits = traits.done();
    out.types.roles = type_roles.done();
    out.globals = global_roles.done();
    out.part_waits = part_waits.done();
    out.event_roles = event_roles.done();
    out.asset_roles = asset_roles.done();
    out.saved_kinds = saved_kinds.done();
    out.types.script = script.map(|(s, _)| s);
    out.lowering.members = lowered.done();
    out.lowering.tool = tool.map(|(t, _)| t).unwrap_or_default();
    out.validate()?;
    Ok(out)
}

#[cfg(test)]
#[path = "../tests/src/words_test.rs"]
mod tests;
