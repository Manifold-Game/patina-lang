//! Rename [C5, dec:523-528; compiler-fixes]: a unit, a unit's var, or a
//! unit's function, renamed everywhere the mod names it.
//!
//! - **The scripts**: every name in the mod's own files that goes to the same
//!   declaration ([`nav::definition`]), inside text's `{…}` too, so a local or
//!   another unit's member of the same name is left alone. An `upgrade`'s reads
//!   of `old.<var>` are the released shape's names and are left as they are.
//! - **The screens** (`.ui.ron`): a bound path names a unit by its key
//!   (`e/game:quest_progress.open`, `all(game:score, by: points)`, a block's
//!   `game:jar--public`), so the key and the var follow.
//! - **The host's data files that name members** (the dialect's
//!   [`data_refs`](patina_sema::dialect::Dialect::data_refs): Manifold's brain files'
//!   `Script("…")`, H2): a name that goes to the var or the function, bare,
//!   `Magpie.shininess` or `world.Seasons.grazing_factor`, and the unit's name in
//!   the last two. A bare name the new name would make two units' is written with
//!   its unit (`Magpie.glint`).
//! - **The archetypes** (`data/archetypes/*.ron`, and patches of archetypes): a
//!   renamed unit's keys, its parts' too (`game:magpie--settings`,
//!   `game:magpie--public`), so a creature still carries it; a creature a game saved
//!   keeps the old key, and the rename warns of it [the owner's decision, 2026-12-05].
//!   A renamed var's field where they set it (`"game:sign--public": (label: …)`, a
//!   patch's `["components", "game:sign--public", "label"]`), so the value still
//!   lands; a saved creature's value follows by the var's `was` [the owner's
//!   decision, 2026-12-05].
//! - **The data files** (a quest's `Check(Script("world.Homes.has_bed"))`, Q1): a
//!   renamed function's name, and a renamed unit's, as in the host's data files above [the
//!   owner's decision, 2026-12-05].
//! - **Saved values**: a renamed var gets `was <old name>`, newest first, so a game's
//!   saved values load into it (dec:3188, "the studio's Rename adds it"). A renamed
//!   unit keeps no saved values yet (the engine's D10): the rename says so.
//! - **Settings** [A1; the owner's decision, 2026-12-05]: a setting is renamed as a
//!   var is, its `was` written the same way, so a placed thing's saved value of it
//!   carries over; the archetypes' fields of the settings part
//!   (`"game:lamp--settings": (reach: …)`) follow.
//!
//! A rename that would change what the mod does is refused ([`same_meaning`]): the mod
//! is checked with the edits made, and every name that is, or was, the new one must go
//! to the declaration it went to before.
//!
//! Anything else under the cursor (a local, a type that isn't a unit, a
//! dependency's) can't be renamed yet: the server says which.

use std::collections::BTreeMap;

use patina_db::Analysis;
use patina_sema::dialect::DataRef;
use patina_sema::items::UnitSig;
use patina_sema::thir::Node;
use patina_syntax::{SyntaxKind as K, SyntaxNode, SyntaxToken, TextRange};

use crate::nav::{self, Place, holds};

/// What a rename renames: a unit of the mod, one of its vars, settings or
/// functions, by index into [`Analysis::units`] and its vars, settings or
/// functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Unit(usize),
    Var(usize, usize),
    Setting(usize, usize),
    Fn(usize, usize),
}

/// The edits a rename makes, by the file's path in the mod (`scripts/counter.pta`,
/// `assets/ui/hud/counter.ui.ron`), each a range of that file's text and what
/// replaces it; and what the author should know of it.
#[derive(Debug, Default)]
pub struct Renamed {
    pub edits: BTreeMap<String, Vec<(TextRange, String)>>,
    pub notes: Vec<String>,
}

/// The quick fix `fix` of `rel`, one that respells a name where it is declared (P0401,
/// P0405), made to respell it everywhere the mod names it: the declaration alone would
/// leave every use naming nothing. `None` when some use can't be told from another
/// thing's.
pub fn everywhere(a: &Analysis, rel: &str, fix: &patina_sema::Fix) -> Option<patina_sema::Fix> {
    let [one] = fix.edits.as_slice() else {
        return Some(fix.clone());
    };
    let own = &a.files[..a.own_files];
    let (_, text, _) = own.iter().find(|(p, ..)| p == rel)?;
    let old = text.get(one.range.start as usize..one.range.end as usize)?;
    let decl = definition(a, rel, text, one.range);
    let mut edits = Vec::new();
    for (file, text, parse) in own {
        let mut found = Vec::new();
        each_token(&parse.tree, &mut |t| {
            if t.kind == K::Ident && t.text == old {
                found.push(t.range);
            }
        });
        for range in found {
            let here = file == rel && range == one.range;
            if !here {
                // Naming nothing, it most likely names this: a type spelled as a value
                // reads as one where it is built (`spot(x: 1)`). A member's name goes
                // by what it is of, which isn't known then.
                match definition(a, file, text, range) {
                    None if text[..range.start as usize].ends_with('.') => return None,
                    Some(place) if decl.as_ref() != Some(&place) => continue,
                    _ => {}
                }
            }
            edits.push(patina_sema::Edit {
                range,
                insert: one.insert.clone(),
                file: (file != rel).then(|| file.clone()),
            });
        }
    }
    Some(patina_sema::Fix {
        title: fix.title.clone(),
        edits,
    })
}

/// What can be renamed under the cursor in `rel`: the range of the name there and
/// its name as it is now. `Ok(None)`: no name. `Err`: a name that can't be renamed,
/// and why.
pub fn prepare(
    a: &Analysis,
    rel: &str,
    text: &str,
    offset: u32,
) -> Result<Option<(TextRange, String)>, String> {
    let Some((range, what)) = at(a, rel, text, offset)? else {
        return Ok(None);
    };
    Ok(Some((range, name_of(a, what).to_string())))
}

/// Rename what is under the cursor in `rel` to `new`.
pub fn rename(
    a: &Analysis,
    rel: &str,
    text: &str,
    offset: u32,
    new: &str,
) -> Result<Renamed, String> {
    let Some((_, what)) = at(a, rel, text, offset)? else {
        return Err("there is no name here to rename".into());
    };
    let old = name_of(a, what).to_string();
    check_new(a, what, new)?;
    let mut out = Renamed::default();
    if old == new {
        return Ok(out);
    }
    let decl = match what {
        What::Unit(ci) => (a.units[ci].file.clone(), a.units[ci].name_range),
        What::Var(ci, vi) => (a.units[ci].file.clone(), a.units[ci].vars[vi].name_range),
        What::Setting(ci, si) => (
            a.units[ci].file.clone(),
            a.units[ci].settings[si].name_range,
        ),
        What::Fn(ci, fi) => (a.units[ci].file.clone(), a.units[ci].fns[fi].name_range),
    };
    // The scripts: each name that goes where the declaration is.
    let upgrade_old = match what {
        What::Var(ci, _) => a.units[ci].upgrade.as_ref().map(|u| u.old.clone()),
        What::Unit(_) | What::Setting(..) | What::Fn(..) => None,
    };
    for (file, text, parse) in &a.files[..a.own_files] {
        let mut found = Vec::new();
        each_token(&parse.tree, &mut |t| {
            if t.kind == K::Ident && t.text == old {
                found.push(t);
            }
        });
        for t in found {
            if upgrade_old
                .as_deref()
                .is_some_and(|o| read_of_old(&parse.tree, t, o))
            {
                continue;
            }
            let place = definition(a, file, text, t.range);
            if place == Some(Place::Mod(decl.0.clone(), decl.1)) {
                out.edit(file, t.range, new);
            }
        }
    }
    // The declaration itself, should the walk have missed it.
    out.edit(&decl.0, decl.1, new);
    match what {
        What::Var(ci, vi) => was_clause(a, ci, Some(vi), None, &old, new, &mut out),
        What::Setting(ci, si) => was_clause(a, ci, None, Some(si), &old, new, &mut out),
        What::Unit(_) | What::Fn(..) => {}
    }
    if !matches!(what, What::Fn(..)) {
        views(a, what, &old, new, &mut out);
    }
    data_ref_edits(a, what, &old, new, &mut out);
    data_scripts(a, what, &old, new, &mut out);
    if let What::Var(ci, _) | What::Setting(ci, _) = what {
        for (file, range) in archetype_fields(a, ci, member_slot(what)) {
            out.edit(file, range, new);
        }
    }
    match what {
        What::Unit(ci) => {
            let c = &a.units[ci];
            let keys = archetypes(a, ci, new, &mut out);
            if !keys.is_empty() {
                out.notes.push(format!(
                    "`{old}` is now `{new}` in the archetypes that carry it: creatures and things a game already saved keep the old key{} {}, so they don't carry `{new}` until they're made again",
                    if keys.len() == 1 { "" } else { "s" },
                    keys.iter()
                        .map(|k| format!("`{k}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if !c.vars.is_empty() {
                out.notes.push(format!(
                    "`{old}` is now `{new}`: a game's saved values of `{old}` don't follow a renamed {} yet (the {} keeps them by its name), so its vars start again at their starting values",
                    a.prelude.words().noun("holder"),
                    a.prelude.words().noun("host")
                ));
            }
            if c.public {
                out.notes.push(format!(
                    "`{old}` is `pub`: other mods that name it break, and publishing grades the rename as a breaking change"
                ));
            }
        }
        What::Var(ci, vi) => {
            if a.units[ci].vars[vi].public {
                out.notes.push(format!(
                    "`{}.{old}` is `pub`: other mods that read it break, and publishing grades the rename as a breaking change",
                    a.units[ci].name
                ));
            }
        }
        What::Setting(ci, si) => {
            if a.units[ci].settings[si].public {
                out.notes.push(format!(
                    "`{}.{old}` is `pub`: other mods that read it break, and publishing grades the rename as a breaking change",
                    a.units[ci].name
                ));
            }
        }
        What::Fn(ci, fi) => {
            if a.units[ci].fns[fi].public {
                out.notes.push(format!(
                    "`{}.{old}` is `pub`: other mods that call it, or whose data files name it, break, and publishing grades the rename as a breaking change",
                    a.units[ci].name
                ));
            }
        }
    }
    for edits in out.edits.values_mut() {
        edits.sort_by_key(|(r, _)| (r.start, r.end));
        edits.dedup();
    }
    Ok(out)
}

/// Whether the mod means what it did once `edits` are made: `before` is its analysis
/// without them and `after` with them. Each name that is `new` (one the rename wrote,
/// or one that was there) goes to the declaration it went to. `Err` says where one
/// doesn't.
pub fn same_meaning(
    before: &Analysis,
    after: &Analysis,
    edits: &BTreeMap<String, Vec<(TextRange, String)>>,
    new: &str,
) -> Result<(), String> {
    // Where a place of the text before is after the edits.
    let moved = |file: &str, at: u32| -> u32 {
        let mut shift = 0i64;
        for (r, insert) in edits.get(file).into_iter().flatten() {
            if r.start >= at {
                break;
            }
            shift += insert.len() as i64 - i64::from(r.len());
        }
        (i64::from(at) + shift) as u32
    };
    for (file, text, parse) in &before.files[..before.own_files] {
        let Some((_, after_text, after_parse)) = after.files.iter().find(|(p, ..)| p == file)
        else {
            continue;
        };
        let mut after_at: BTreeMap<u32, TextRange> = BTreeMap::new();
        each_token(&after_parse.tree, &mut |t| {
            after_at.insert(t.range.start, t.range);
        });
        let written = |r: TextRange| {
            edits.get(file).is_some_and(|es| {
                es.iter()
                    .any(|(e, insert)| *e == r && !r.is_empty() && insert == new)
            })
        };
        let mut wrong = None;
        each_token(&parse.tree, &mut |t| {
            if wrong.is_some() || t.kind != K::Ident || !(t.text == new || written(t.range)) {
                return;
            }
            let was = definition(before, file, text, t.range).map(|p| match p {
                Place::Mod(f, r) => (f.clone(), Some(moved(&f, r.start)), None),
                Place::Prelude(d) => (String::new(), None, Some(d)),
                Place::Dep(m, d) => (m, None, Some(d)),
            });
            let now = after_at
                .get(&moved(file, t.range.start))
                .and_then(|r| definition(after, file, after_text, *r))
                .map(|p| match p {
                    Place::Mod(f, r) => (f, Some(r.start), None),
                    Place::Prelude(d) => (String::new(), None, Some(d)),
                    Place::Dep(m, d) => (m, None, Some(d)),
                });
            if was != now {
                let line = 1 + text[..t.range.start as usize].matches('\n').count();
                wrong = Some(format!(
                    "`{new}` already means something else at {file}, line {line}: the program would change. Choose another name"
                ));
            }
        });
        if let Some(why) = wrong {
            return Err(why);
        }
    }
    Ok(())
}

/// `text` with `edits` made, which are in order and don't overlap.
pub fn edited(text: &str, edits: &[(TextRange, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (r, insert) in edits {
        out.push_str(&text[at..(r.start as usize).max(at)]);
        out.push_str(insert);
        at = (r.end as usize).max(at);
    }
    out.push_str(&text[at..]);
    out
}

impl Renamed {
    fn edit(&mut self, file: &str, range: TextRange, insert: &str) {
        self.edits
            .entry(file.to_string())
            .or_default()
            .push((range, insert.to_string()));
    }
}

fn name_of(a: &Analysis, what: What) -> &str {
    match what {
        What::Unit(ci) => &a.units[ci].name,
        What::Var(ci, vi) => &a.units[ci].vars[vi].name,
        What::Setting(ci, si) => &a.units[ci].settings[si].name,
        What::Fn(ci, fi) => &a.units[ci].fns[fi].name,
    }
}

/// A var or a setting of a unit, as the part that holds it counts it: the
/// var's index, or the setting's in the settings part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Var(usize),
    Setting(usize),
}

fn member_slot(what: What) -> Slot {
    match what {
        What::Setting(_, si) => Slot::Setting(si),
        What::Var(_, vi) => Slot::Var(vi),
        // Only a var's or a setting's fields are asked for.
        What::Unit(_) | What::Fn(..) => Slot::Var(usize::MAX),
    }
}

/// Where the name at `range` is declared: go-to-definition's answer, or, for the var
/// a line changes in place (`clicks += 1`, `xs.add(1)`, `m["a"] = 1`: a place and not an
/// expression), the var's declaration.
fn definition(a: &Analysis, rel: &str, text: &str, range: TextRange) -> Option<Place> {
    if let Some(place) = nav::definition(a, rel, text, range.start) {
        return Some(place);
    }
    let starts = |at: TextRange| {
        at.start <= range.start
            && text
                .get(at.start as usize..range.start as usize)
                .is_some_and(|before| before.trim().is_empty())
    };
    let mut found = None;
    for (ci, _, body, file) in &a.bodies {
        if file != rel || !holds(body.range, range.start) {
            continue;
        }
        patina_sema::thir::walk(&body.stmts, &mut |n| {
            let at = match n {
                Node::Stmt(s) => s.range(),
                Node::Expr(e) => e.range,
            };
            if let Some(patina_sema::thir::Place::Var(vi)) = patina_sema::thir::changes(&n)
                && found.is_none()
                && starts(at)
            {
                let c = &a.units[*ci];
                found = c
                    .vars
                    .get(vi)
                    .map(|v| Place::Mod(c.file.clone(), v.name_range));
            }
            found.is_none()
        });
    }
    found
}

/// What the cursor is on, and the range of its name there.
fn at(
    a: &Analysis,
    rel: &str,
    text: &str,
    offset: u32,
) -> Result<Option<(TextRange, What)>, String> {
    if crate::data::is_view(a, rel) {
        return Ok(crate::data::view_binding(a, text, offset));
    }
    if rel.starts_with("data/archetypes/") && rel.ends_with(".ron") {
        return Ok(archetype_key(a, rel, offset).or_else(|| archetype_field(a, rel, offset)));
    }
    if rel.ends_with(".ron") {
        return Ok(data_ref_at(a, rel, offset).or_else(|| data_slot(a, rel, offset)));
    }
    let Some((_, _, parse)) = a.files.iter().find(|(p, ..)| p == rel) else {
        return Ok(None);
    };
    let mut under = None;
    each_token(&parse.tree, &mut |t| {
        if t.kind == K::Ident && holds(t.range, offset) && under.is_none() {
            under = Some(t.range);
        }
    });
    let Some(range) = under else { return Ok(None) };
    let word = &text[range.start as usize..range.end as usize];
    let Some(place) = definition(a, rel, text, range) else {
        return Err(format!(
            "`{word}` can't be renamed: where it is declared isn't known"
        ));
    };
    let (file, decl) = match place {
        Place::Mod(file, decl) => (file, decl),
        Place::Prelude(_) => {
            return Err(format!("`{word}` is the host's: it can't be renamed"));
        }
        Place::Dep(module, _) => {
            return Err(format!("`{word}` is `{module}`'s: rename it in that mod"));
        }
    };
    let mine = |c: &&UnitSig| c.foreign.is_none() && c.file == file;
    for (ci, c) in a.units.iter().enumerate() {
        if !mine(&c) {
            continue;
        }
        if c.name_range == decl && c.is_attached() {
            return Ok(Some((range, What::Unit(ci))));
        }
        if let Some(vi) = c.vars.iter().position(|v| v.name_range == decl) {
            return Ok(Some((range, What::Var(ci, vi))));
        }
        if let Some(si) = c.settings.iter().position(|s| s.name_range == decl) {
            return Ok(Some((range, What::Setting(ci, si))));
        }
        if let Some(fi) = c.fns.iter().position(|f| f.name_range == decl && own_fn(f)) {
            return Ok(Some((range, What::Fn(ci, fi))));
        }
    }
    let a_holder = patina_sema::surface::a(a.prelude.words().noun("holder"));
    Err(format!(
        "`{word}` can't be renamed yet: {a_holder}, and {a_holder}'s var, setting or function, can"
    ))
}

/// Whether `new` can name what is renamed: a name, of the right case, that nothing
/// beside it has.
fn check_new(a: &Analysis, what: What, new: &str) -> Result<(), String> {
    let mut chars = new.chars();
    let first = chars.next().ok_or("the new name is empty")?;
    if !(first.is_ascii_alphabetic() || first == '_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(format!(
            "`{new}` isn't a name: letters, digits and `_`, not a digit first"
        ));
    }
    if patina_syntax::is_reserved(new) || a.prelude.surface.is_reserved(new) {
        return Err(format!("`{new}` is a reserved word"));
    }
    match what {
        What::Unit(ci) => {
            if !first.is_ascii_uppercase() {
                return Err(format!(
                    "{}'s name starts with a capital: `{}`",
                    patina_sema::surface::a(a.prelude.words().noun("holder")),
                    capitalised(new)
                ));
            }
            let taken = a
                .units
                .iter()
                .enumerate()
                .any(|(i, c)| i != ci && c.name == new)
                || a.prelude.structs.iter().any(|s| s.name == new)
                || a.prelude.enums.iter().any(|e| e.name == new)
                || a.prelude.traits.iter().any(|t| t.name == new)
                || a.prelude.types.iter().any(|t| t.name == new);
            if taken {
                return Err(format!("`{new}` already names a type"));
            }
        }
        What::Var(ci, _) | What::Setting(ci, _) | What::Fn(ci, _) => {
            if first.is_ascii_uppercase() {
                let kind = match what {
                    What::Var(..) => "var",
                    What::Setting(..) => "setting",
                    _ => "function",
                };
                return Err(format!(
                    "a {kind}'s name starts with a small letter: `{}`",
                    lower(new)
                ));
            }
            let c = &a.units[ci];
            let (vi, si, fi) = match what {
                What::Var(_, vi) => (Some(vi), None, None),
                What::Setting(_, si) => (None, Some(si), None),
                What::Fn(_, fi) => (None, None, Some(fi)),
                What::Unit(_) => (None, None, None),
            };
            let taken = c
                .vars
                .iter()
                .enumerate()
                .any(|(i, v)| Some(i) != vi && v.name == new)
                || c.settings
                    .iter()
                    .enumerate()
                    .any(|(i, s)| Some(i) != si && s.name == new)
                || c.needs.iter().any(|n| n.name == new)
                || c.fns
                    .iter()
                    .enumerate()
                    .any(|(i, f)| Some(i) != fi && f.name == new)
                || c.events.iter().any(|e| e.name == new);
            if taken {
                return Err(format!("`{}` already has a member `{new}`", c.name));
            }
        }
    }
    Ok(())
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_ascii_lowercase().to_string() + c.as_str())
        .unwrap_or_default()
}

fn each_token<'t>(n: &'t SyntaxNode, f: &mut dyn FnMut(&'t SyntaxToken)) {
    for t in n.descendant_tokens() {
        f(t);
    }
}

/// Whether `t` is read as a field of the upgrade's `old` (`old.clicks`): the
/// released shape's name.
fn read_of_old(tree: &SyntaxNode, t: &SyntaxToken, old: &str) -> bool {
    let tokens: Vec<&SyntaxToken> = tree
        .descendant_tokens()
        .into_iter()
        .filter(|x| !x.kind.is_trivia() && x.range.end <= t.range.start)
        .collect();
    matches!(tokens.as_slice(), [.., o, dot] if dot.text == "." && o.text == old)
}

/// The var's or the setting's `was` list with `old` first, newest first (dec:3188;
/// a setting's [A1]): added after the declaration, or `old` put at the head of the
/// list it has. `new` leaves the list should it be there (a rename back), and the
/// clause goes when nothing is left.
fn was_clause(
    a: &Analysis,
    ci: usize,
    vi: Option<usize>,
    si: Option<usize>,
    old: &str,
    new: &str,
    out: &mut Renamed,
) {
    let c = &a.units[ci];
    let (kind, name_range, was) = match (vi, si) {
        (Some(vi), _) => (K::VarMember, c.vars[vi].name_range, &c.vars[vi].was),
        (None, Some(si)) => (
            K::SettingMember,
            c.settings[si].name_range,
            &c.settings[si].was,
        ),
        (None, None) => return,
    };
    let Some((_, _, parse)) = a.files.iter().find(|(p, ..)| *p == c.file) else {
        return;
    };
    let Some(member) = parse.tree.descendants().into_iter().find(|n| {
        n.kind == kind && n.range.start <= name_range.start && name_range.end <= n.range.end
    }) else {
        return;
    };
    let mut names: Vec<String> = vec![old.to_string()];
    for w in was {
        if w != new && !names.contains(w) {
            names.push(w.clone());
        }
    }
    let clause = format!("was {}", names.join(", "));
    match member.node(K::WasClause) {
        Some(w) => out.edit(&c.file, w.range, &clause),
        None => {
            // After the declaration's last word: its value, its type or its name.
            let last = member
                .descendant_tokens()
                .into_iter()
                .rfind(|t| !t.kind.is_trivia() && t.kind != K::Newline && t.kind != K::LineBreak);
            if let Some(last) = last {
                out.edit(
                    &c.file,
                    TextRange::empty(last.range.end),
                    &format!(" {clause}"),
                );
            }
        }
    }
}

/// The screens' bound paths that name the unit, or its var.
fn views(a: &Analysis, what: What, old: &str, new: &str, out: &mut Renamed) {
    let ci = match what {
        What::Unit(ci) | What::Var(ci, _) | What::Setting(ci, _) | What::Fn(ci, _) => ci,
    };
    let ns = a.prelude.key_ns(&a.mod_id);
    let snake = patina_sema::items::snake(&a.units[ci].name);
    let key = format!("{ns}:{snake}");
    let Some(data) = a.backend.data_files() else {
        return;
    };
    for (file, text) in &a.views {
        let mut strings = data.view_bindings(text);
        strings.extend(data.view_subject(text));
        for (path, range) in strings {
            // A string written with escapes isn't its text: left alone.
            if text.get(range.start as usize..range.end as usize) != Some(path.as_str()) {
                continue;
            }
            for at in key_at(&path, &key) {
                let start = range.start + at as u32;
                let after = &path[at + key.len()..];
                match what {
                    What::Unit(_) => {
                        let s = start + (ns.len() + 1) as u32;
                        let new_snake = patina_sema::items::snake(new);
                        out.edit(file, TextRange::new(s, s + snake.len() as u32), &new_snake);
                    }
                    What::Fn(..) => {}
                    What::Var(..) | What::Setting(..) => {
                        // `…counter.clicks`, or a block's part `…jar--public.clicks`.
                        let part = if after.starts_with("--") {
                            after.find(['.', ',', ')', ' ']).unwrap_or(after.len())
                        } else {
                            0
                        };
                        if let Some(rest) = after[part..].strip_prefix('.')
                            && word_at(rest, old)
                        {
                            let s = start + (key.len() + part + 1) as u32;
                            out.edit(file, TextRange::new(s, s + old.len() as u32), new);
                        }
                        // `all(game:score, by: points, …)`.
                        if path.starts_with("all(")
                            && let Some(by) = after.find("by:")
                        {
                            let rest = &after[by + 3..];
                            let pad = rest.len() - rest.trim_start().len();
                            if word_at(&rest[pad..], old) {
                                let s = start + (key.len() + by + 3 + pad) as u32;
                                out.edit(file, TextRange::new(s, s + old.len() as u32), new);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Where `key` stands as a whole key in `path`: not part of a longer name either
/// side (a block's `game:jar--public` is the key `game:jar`).
fn key_at(path: &str, key: &str) -> Vec<usize> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    path.match_indices(key)
        .map(|(i, _)| i)
        .filter(|&i| {
            let before = path[..i].chars().next_back();
            let after = path[i + key.len()..].chars().next();
            !before.is_some_and(|c| ident(c) || c == '-' || c == ':' || c == '.')
                && !after.is_some_and(ident)
        })
        .collect()
}

/// Whether `s` starts with the word `w`, and no longer name.
fn word_at(s: &str, w: &str) -> bool {
    s.strip_prefix(w)
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// A function the unit's own source writes, not one the build makes (a
/// getter, a held value's, a default's or a handler's): what a brain file and a
/// rename can name.
fn own_fn(f: &patina_sema::items::FnSig) -> bool {
    f.getter.is_none() && f.held.is_none() && f.default_of.is_none() && f.of_handler.is_none()
}

/// The member of `c` a brain file's name can stand for, as the brain check
/// resolves it: an own function, a setting or a var.
fn member_of(c: &UnitSig, name: &str) -> Option<Member> {
    if let Some(fi) = c.fns.iter().position(|f| f.name == name && own_fn(f)) {
        return Some(Member::Fn(fi));
    }
    if let Some(si) = c.settings.iter().position(|s| s.name == name) {
        return Some(Member::Setting(si));
    }
    c.vars.iter().position(|v| v.name == name).map(Member::Var)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Member {
    Fn(usize),
    Var(usize),
    Setting(usize),
}

/// A `Script("…")` name of the mod's own, in parts: the unit it writes (with
/// where that starts in the name) and the member's name (and where it starts).
/// `None` for another mod's (`base-logic:flee_score`).
struct SlotName<'s> {
    unit: Option<(&'s str, usize)>,
    member: (&'s str, usize),
}

fn slot_name<'s>(a: &Analysis, name: &'s str) -> Option<SlotName<'s>> {
    if name.contains(':') {
        return None;
    }
    // A world unit's function (`world.Seasons.grazing_factor`), under the host's
    // world ([`patina_sema::GlobalRole::World`]).
    let world = a.prelude.surface.global_for(patina_sema::GlobalRole::World);
    let (rest, at) = match world.and_then(|w| Some((w, name.strip_prefix(w)?.strip_prefix('.')?))) {
        Some((w, rest)) => (rest, w.len() + 1),
        None => (name, 0),
    };
    Some(match rest.split_once('.') {
        Some((c, m)) => SlotName {
            unit: Some((c, at)),
            member: (m, at + c.len() + 1),
        },
        None => SlotName {
            unit: None,
            member: (rest, at),
        },
    })
}

/// The unit a slot's name goes to, and its member, as the brain check
/// resolves it [H2]: the unit it writes, or the one unit of the mod that
/// has a bare name.
fn slot_target(a: &Analysis, n: &SlotName<'_>) -> Option<(usize, Option<Member>)> {
    let mine = |c: &UnitSig| c.foreign.is_none() && c.is_attached();
    let ci = match n.unit {
        Some((comp, _)) => a.units.iter().position(|c| mine(c) && c.name == comp)?,
        None => {
            let mut found = a
                .units
                .iter()
                .enumerate()
                .filter(|(_, c)| mine(c) && member_of(c, n.member.0).is_some());
            let (ci, _) = found.next()?;
            if found.next().is_some() {
                return None;
            }
            ci
        }
    };
    Some((ci, member_of(&a.units[ci], n.member.0)))
}

/// Every place the host's data files name a member of the mod's units
/// ([`patina_sema::dialect::Dialect::data_refs`]: Manifold's brain files'
/// `Script("…")`s), as a rename follows into them. A name written with escapes isn't
/// its text: left alone.
fn data_refs(a: &Analysis) -> Vec<DataRef> {
    a.backend
        .dialect()
        .data_refs(&a.assets)
        .into_iter()
        .filter(|r| r.range.end - r.range.start == r.name.len() as u32)
        .collect()
}

/// What the cursor is on in a host data file's member name: the unit part of
/// `Magpie.shininess`, or the member it names.
fn data_ref_at(a: &Analysis, rel: &str, offset: u32) -> Option<(TextRange, What)> {
    let refs = data_refs(a);
    let r = refs
        .iter()
        .find(|r| r.file == rel && holds(r.range, offset))?;
    let n = slot_name(a, &r.name)?;
    let (ci, member) = slot_target(a, &n)?;
    let start = r.range.start;
    if let Some((comp, at)) = n.unit {
        let range = TextRange::new(start + at as u32, start + (at + comp.len()) as u32);
        if holds(range, offset) {
            return Some((range, What::Unit(ci)));
        }
    }
    let (m, at) = n.member;
    let range = TextRange::new(start + at as u32, start + (at + m.len()) as u32);
    match member? {
        Member::Fn(fi) => Some((range, What::Fn(ci, fi))),
        Member::Var(vi) => Some((range, What::Var(ci, vi))),
        Member::Setting(si) => Some((range, What::Setting(ci, si))),
    }
}

/// The host data files' names that go to what is renamed [H2]: a unit's name where
/// one writes it, a var's or a function's where one names it. A bare name another
/// unit would also have after the rename is written with its unit, as Manifold's
/// brain check asks (P0481).
fn data_ref_edits(a: &Analysis, what: What, old: &str, new: &str, out: &mut Renamed) {
    let (ci, member) = match what {
        What::Unit(ci) => (ci, None),
        What::Var(ci, vi) => (ci, Some(Member::Var(vi))),
        What::Setting(ci, si) => (ci, Some(Member::Setting(si))),
        What::Fn(ci, fi) => (ci, Some(Member::Fn(fi))),
    };
    let comp = &a.units[ci];
    let clash = a.units.iter().enumerate().any(|(i, c)| {
        i != ci && c.foreign.is_none() && c.is_attached() && member_of(c, new).is_some()
    });
    for r in data_refs(a) {
        let Some(n) = slot_name(a, &r.name) else {
            continue;
        };
        if slot_target(a, &n).map(|(c, _)| c) != Some(ci) {
            continue;
        }
        let (file, start) = (r.file.as_str(), r.range.start);
        match member {
            None => {
                if let Some((c, at)) = n.unit
                    && c == old
                {
                    let s = start + at as u32;
                    out.edit(file, TextRange::new(s, s + c.len() as u32), new);
                }
            }
            Some(m) => {
                let (name, at) = n.member;
                if name != old || member_of(comp, name) != Some(m) {
                    continue;
                }
                let s = start + at as u32;
                let range = TextRange::new(s, s + name.len() as u32);
                if n.unit.is_none() && clash {
                    out.edit(file, range, &format!("{}.{new}", comp.name));
                } else {
                    out.edit(file, range, new);
                }
            }
        }
    }
}

/// The archetype files' keys that name unit `ci` of the mod, each with where
/// its unit's name is in it: its own key and its parts'
/// (`game:magpie--settings`), as a map's key or a patch's path names them
/// ([`patina_backend::DataFiles::archetype_keys`]). A key written with escapes isn't
/// its text: left alone.
fn archetype_keys(a: &Analysis, ci: usize) -> Vec<(&str, TextRange, &str)> {
    let c = &a.units[ci];
    let Some(data) = a.backend.data_files() else {
        return Vec::new();
    };
    if c.foreign.is_some() || !c.is_attached() {
        return Vec::new();
    }
    let ns = a.prelude.key_ns(&a.mod_id);
    let snake = patina_sema::items::snake(&c.name);
    let mut out = Vec::new();
    for (file, text) in &a.archetypes {
        for t in data.archetype_keys(text) {
            let key = t.text.as_str();
            let Some(local) = key.strip_prefix(ns).and_then(|k| k.strip_prefix(':')) else {
                continue;
            };
            let is_part = patina_backend::belongs_to(local, &snake);
            if !is_part || text.get(t.start..t.end) != Some(key) {
                continue;
            }
            let s = (t.start + ns.len() + 1) as u32;
            let range = TextRange::new(s, s + snake.len() as u32);
            let key = &text[t.start..t.end];
            out.push((file.as_str(), range, key));
        }
    }
    out
}

/// The archetypes' keys that name the renamed unit, renamed with it [the
/// owner's decision, 2026-12-05]: the keys it had, for the warning that a saved
/// creature keeps them.
fn archetypes(a: &Analysis, ci: usize, new: &str, out: &mut Renamed) -> Vec<String> {
    let new_snake = patina_sema::items::snake(new);
    let mut keys: Vec<String> = Vec::new();
    for (file, range, key) in archetype_keys(a, ci) {
        out.edit(file, range, &new_snake);
        if !keys.iter().any(|k| k == key) {
            keys.push(key.to_string());
        }
    }
    keys
}

/// What the cursor is on in an archetype file: the unit's name in a key of
/// one of the mod's units (`game:magpie--settings`).
fn archetype_key(a: &Analysis, rel: &str, offset: u32) -> Option<(TextRange, What)> {
    (0..a.units.len()).find_map(|ci| {
        archetype_keys(a, ci)
            .into_iter()
            .find(|(file, range, _)| *file == rel && holds(*range, offset))
            .map(|(_, range, _)| (range, What::Unit(ci)))
    })
}

/// The archetype files' field names that set var or setting `slot` of unit
/// `ci`: in a value of the part that holds it (`"game:sign--public": (label: …)`,
/// `"game:lamp--settings": (reach: …)`), or a patch's path step after that part
/// ([`patina_backend::DataFiles::archetype_fields`]) [the owner's decisions, 2026-12-05;
/// a setting's, A1]. A name written with escapes isn't its text: left alone.
fn archetype_fields(a: &Analysis, ci: usize, slot: Slot) -> Vec<(&str, TextRange)> {
    let c = &a.units[ci];
    let Some(data) = a.backend.data_files() else {
        return Vec::new();
    };
    if c.foreign.is_some() || !c.is_attached() {
        return Vec::new();
    }
    let ns = a.prelude.key_ns(&a.mod_id);
    let (settings, i, name) = match slot {
        Slot::Var(vi) => match c.vars.get(vi) {
            Some(v) => (false, vi, v.name.as_str()),
            None => return Vec::new(),
        },
        Slot::Setting(si) => match c.settings.get(si) {
            Some(s) => (true, si, s.name.as_str()),
            None => return Vec::new(),
        },
    };
    let Some(part) = a
        .backend
        .saved_parts(c)
        .into_iter()
        .find(|p| p.settings == settings && p.members.contains(&i))
    else {
        return Vec::new();
    };
    let key = format!("{ns}:{}", part.local_id);
    let mut out = Vec::new();
    for (file, text) in &a.archetypes {
        for (k, t) in data.archetype_fields(text) {
            if k == key && t.text == name && text.get(t.start..t.end) == Some(name) {
                out.push((file.as_str(), TextRange::new(t.start as u32, t.end as u32)));
            }
        }
    }
    out
}

/// What the cursor is on in an archetype file: a field that sets a var or a setting
/// of one of the mod's units (`label` in `"game:sign--public": (label: …)`,
/// `reach` in `"game:lamp--settings": (reach: …)`).
fn archetype_field(a: &Analysis, rel: &str, offset: u32) -> Option<(TextRange, What)> {
    a.units.iter().enumerate().find_map(|(ci, c)| {
        let vars = (0..c.vars.len()).map(|vi| What::Var(ci, vi));
        let settings = (0..c.settings.len()).map(|si| What::Setting(ci, si));
        vars.chain(settings).find_map(|what| {
            archetype_fields(a, ci, member_slot(what))
                .into_iter()
                .find(|(file, range)| *file == rel && holds(*range, offset))
                .map(|(_, range)| (range, what))
        })
    })
}

/// A data script (`Script("world.<Component>.<function>")`, the host's data script
/// type under its global) a data file writes that names one of the mod's units [Q1]: its file, the unit, and where the unit's
/// name and the function's are in the file, with the function's name. A name
/// written with escapes isn't its text: left alone.
struct DataScript<'a> {
    file: &'a str,
    ci: usize,
    unit: TextRange,
    function: (&'a str, TextRange),
}

fn data_script_names(a: &Analysis) -> Vec<DataScript<'_>> {
    let mut out = Vec::new();
    // The host's world a name is written under (`world.`).
    let Some(global) = a
        .prelude
        .script()
        .and(a.prelude.surface.global_for(patina_sema::GlobalRole::World))
    else {
        return out;
    };
    for u in &a.scripts {
        if u.range.end - u.range.start != u.name.len() as u32 {
            continue;
        }
        let Some((comp, f)) = u
            .name
            .strip_prefix(global)
            .and_then(|rest| rest.strip_prefix('.'))
            .and_then(|rest| rest.split_once('.'))
        else {
            continue;
        };
        let Some(ci) = a
            .units
            .iter()
            .position(|c| c.foreign.is_none() && c.is_attached() && c.name == comp)
        else {
            continue;
        };
        let at = u.range.start + global.len() as u32 + 1;
        let unit = TextRange::new(at, at + comp.len() as u32);
        let fat = unit.end + 1;
        out.push(DataScript {
            file: &u.file,
            ci,
            unit,
            function: (f, TextRange::new(fat, fat + f.len() as u32)),
        });
    }
    out
}

/// The function a data file's script names, by index into its unit's.
fn data_script_fn(a: &Analysis, s: &DataScript<'_>) -> Option<usize> {
    a.units[s.ci]
        .fns
        .iter()
        .position(|f| own_fn(f) && f.name == s.function.0)
}

/// The data files' `Script("…")` names that go to what is renamed, as the brain
/// files' do [Q1; the owner's decision, 2026-12-05]: a unit's name where one
/// writes it, a function's where one names it. A var is no `Script`'s.
fn data_scripts(a: &Analysis, what: What, old: &str, new: &str, out: &mut Renamed) {
    for s in data_script_names(a) {
        match what {
            What::Unit(ci) if s.ci == ci => {
                out.edit(s.file, s.unit, new);
            }
            What::Fn(ci, fi)
                if s.ci == ci && s.function.0 == old && data_script_fn(a, &s) == Some(fi) =>
            {
                out.edit(s.file, s.function.1, new);
            }
            _ => {}
        }
    }
}

/// What the cursor is on in a data file's `Script("world.Homes.has_bed")`: the
/// unit's name, or the function's.
fn data_slot(a: &Analysis, rel: &str, offset: u32) -> Option<(TextRange, What)> {
    let names = data_script_names(a);
    let s = names
        .iter()
        .find(|s| s.file == rel && s.unit.start <= offset && offset <= s.function.1.end)?;
    if holds(s.unit, offset) {
        return Some((s.unit, What::Unit(s.ci)));
    }
    if holds(s.function.1, offset) {
        return data_script_fn(a, s).map(|fi| (s.function.1, What::Fn(s.ci, fi)));
    }
    None
}
