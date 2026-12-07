//! Screens and HUD layers checked against the scripts (decisions, "Networking and
//! UI"; screens-from-scripts §1.5): a binding that names this mod's component and var
//! must name a real one, and only `sync` state reaches a screen. A `sync(owner)` var
//! bound under a subject other than the reader (`me`, or a team of theirs) is a
//! warning: only its owner sees it (P0626) [C5]. A client component's
//! var is each machine's own, kept on the entity there, so this machine's screens and
//! HUD layers show it too (`Bind("me/game:zoom.level")`) [P6; client-team, E1].
//!
//! The binding grammar is the engine's (`[subject "/"] component ("." field)*`, and
//! `all(<component>, …)` list sources); this check reads the paths a `.ui.ron` file
//! binds (`Bind("…")`, `binding: "…"`, `source: "…"`) and looks at those in the mod's
//! own namespace. The engine's `check_path` stays the authority for everything else.

use crate::kinds::ManifoldKinds;
use patina_sema::{Audience, Diagnostic, Edit, Ty, UnitSig};
use patina_syntax::TextRange;

use crate::decls::snake;

/// Every bound path in a screen file: its text and its range (inside the quotes).
/// The file is read as RON ([`crate::ron`]): `Bind("…")`, `Until("…")` (a
/// countdown, [`until_paths`]), `binding: "…"` and `source: "…"` with any spacing,
/// and never inside a comment or a string.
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
        let bind = (w[0].ident("Bind") || w[0].ident("Until")) && w[1].punct('(');
        let field = (w[0].ident("binding") || w[0].ident("source")) && w[1].punct(':');
        if bind || field {
            take(&w[2]);
        }
    }
    out.sort_by_key(|(_, r)| r.start);
    out
}

/// Where a screen file counts down to a bound value (`Until("…")`), by the start of
/// its range: the value must be a `Moment` [screens-text-1 E4; catchup-countdown].
pub fn until_paths(text: &str) -> Vec<u32> {
    let toks = crate::ron::tokens(text);
    toks.windows(3)
        .filter(|w| w[0].ident("Until") && w[1].punct('(') && w[2].text().is_some())
        .map(|w| w[2].start as u32)
        .collect()
}

/// A screen document's block subject, `subject: Block(with: "game:jar--public")`: the
/// key it names and where (inside the quotes) [screens-text-1].
pub fn block_subject(text: &str) -> Option<(String, TextRange)> {
    let toks = crate::ron::tokens(text);
    let at = toks
        .windows(3)
        .position(|w| w[0].ident("subject") && w[1].punct(':') && w[2].ident("Block"))?;
    let rest = &toks[at + 3..];
    let with = rest
        .windows(3)
        .take_while(|w| !w[0].punct(')'))
        .find(|w| w[0].ident("with") && w[1].punct(':'))?;
    let key = with[2].text()?;
    Some((
        key.to_string(),
        TextRange::new(with[2].start as u32, with[2].end as u32),
    ))
}

/// The first choice of a bound path's subject that is not the player reading the
/// screen: not `me`, and not a team of theirs, whose `sync(owner)` state its
/// members see [Q4]. A path with no subject reads `me`.
fn not_the_readers(path: &str) -> Option<&str> {
    let (subject, _) = path.rsplit_once('/')?;
    subject
        .split('|')
        .map(str::trim)
        .find(|s| *s != "me" && !s.starts_with("team("))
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

/// The block components the mod's blocks keep on their cells, by the engine's key
/// (`game:jar--public`): what a screen about a block shows [screens-text-1].
fn held<'c>(mod_id: &str, components: &'c [UnitSig]) -> Vec<(String, &'c UnitSig)> {
    components
        .iter()
        .filter(|c| c.is_attached() && c.foreign.is_none())
        .filter(|c| {
            components
                .iter()
                .any(|b| b.is_block() && b.needs.iter().any(|n| n.component == c.name))
        })
        .filter_map(|c| Some((crate::decls::held_part(c)?.key(mod_id), c)))
        .collect()
}

/// A bound path in the mod's own namespace, taken apart.
struct Named {
    /// The path up to its fields, its subject included (`me/game:counter.count`).
    component_path: String,
    /// The component's name after the namespace: its snake-case name, or a block's
    /// component's engine key (`jar--public`).
    comp: String,
    /// The var it reads, if any.
    var: Option<String>,
    /// A list source (`all(game:score, …)`): only the component must exist.
    list: bool,
}

/// `bound` taken apart, if it names a component of the namespace `prefix`
/// (`game:`).
fn named(bound: &str, prefix: &str) -> Option<Named> {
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
        None => (bound.to_string(), false),
    };
    let after_subject = component_path.rsplit('/').next().unwrap_or(&component_path);
    let local = after_subject.strip_prefix(prefix)?;
    let mut chain = local.split('.');
    let comp = chain.next().unwrap_or("").to_string();
    let var = chain.next().map(str::to_string);
    Some(Named {
        component_path,
        comp,
        var,
        list,
    })
}

/// The component a binding names by `comp`: by its snake-case name, or a block's
/// component by its engine key (`jar--public`).
fn component_named<'c>(
    comp: &str,
    prefix: &str,
    components: &'c [UnitSig],
    held: &[(String, &'c UnitSig)],
) -> Option<&'c UnitSig> {
    let block_key = format!("{prefix}{comp}");
    components
        .iter()
        .find(|c| c.is_attached() && snake(&c.name) == comp)
        .or_else(|| held.iter().find(|(k, _)| *k == block_key).map(|(_, c)| *c))
}

/// A var of the mod's own component that a screen file shows: a binding the check
/// passes, of a `sync` var or a client component's ([`shown`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The screen file.
    pub screen: String,
    /// The component's name, as the script writes it, and the var's.
    pub component: String,
    pub var: String,
}

/// Every var of the mod's own components that the screen file `path` shows: what
/// [`gone`] holds the next build to [C5].
pub fn shown(path: &str, text: &str, mod_id: &str, components: &[UnitSig]) -> Vec<Shown> {
    let prefix = format!("{mod_id}:");
    let held = held(mod_id, components);
    let mut out: Vec<Shown> = Vec::new();
    for (bound, _) in bound_paths(text) {
        let Some(n) = named(&bound, &prefix) else {
            continue;
        };
        let (false, Some(var)) = (n.list, n.var) else {
            continue;
        };
        let Some(c) = component_named(&n.comp, &prefix, components, &held) else {
            continue;
        };
        let showable = c
            .var(&var)
            .is_some_and(|(_, v)| v.audience != Audience::Server || c.client.is_some());
        let s = Shown {
            screen: path.to_string(),
            component: c.name.clone(),
            var,
        };
        if showable && !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// The screens checked both ways [C5]: each var the last build's screens showed
/// (`was`, from [`shown`]) that a screen still binds, and that the script has since
/// taken away or made no longer `sync`, is the script's error too (P0630), at the
/// component or at the var, beside the screen file's own (P0602, P0603). `screens`
/// gives a screen file's text by its path, `scripts` a script's. With the errors, the
/// vars they stand for, which the next build holds to again: an error stays until
/// the var is back or the screen no longer binds it.
pub fn gone<'t>(
    was: &[Shown],
    mod_id: &str,
    components: &[UnitSig],
    screens: &dyn Fn(&str) -> Option<&'t str>,
    scripts: &dyn Fn(&str) -> Option<&'t str>,
) -> (Vec<Diagnostic>, Vec<Shown>) {
    let prefix = format!("{mod_id}:");
    let held = held(mod_id, components);
    let mut out = Vec::new();
    let mut standing = Vec::new();
    for s in was {
        let Some(text) = screens(&s.screen) else {
            continue;
        };
        // Where the screen still binds it, by the component it is now.
        let Some(at) = bound_paths(text).into_iter().find_map(|(bound, range)| {
            let n = named(&bound, &prefix)?;
            let c = component_named(&n.comp, &prefix, components, &held)?;
            (!n.list && c.name == s.component && n.var.as_deref() == Some(s.var.as_str()))
                .then_some(range)
        }) else {
            continue;
        };
        let Some(c) = components
            .iter()
            .find(|c| c.is_attached() && c.name == s.component)
        else {
            continue;
        };
        let line = text[..at.start as usize].matches('\n').count() + 1;
        let screen = s.screen.rsplit('/').next().unwrap_or(&s.screen);
        match c.var(&s.var) {
            None => out.push(
                Diagnostic::error(
                    "P0630",
                    c.name_range,
                    format!(
                        "`{}` is shown by {screen} (line {line}): removing it leaves that binding with nothing to show",
                        s.var
                    ),
                )
                .help("put it back, or change the screen's binding")
                .in_file(&c.file),
            ),
            Some((_, v)) if v.audience == Audience::Server && c.client.is_none() => {
                let mut d = Diagnostic::error(
                    "P0630",
                    v.name_range,
                    format!(
                        "`{}.{}` is shown by {screen} (line {line}): without `sync` no screen can show it",
                        c.name, s.var
                    ),
                )
                .help("put `sync` back, or take the binding out of the screen")
                .in_file(&c.file);
                if let Some(at) = scripts(&c.file).and_then(|t| var_keyword(t, v.name_range)) {
                    d = d.fix_edits(
                        format!("Add `sync` to `{}.{}`", c.name, s.var),
                        vec![Edit {
                            range: TextRange::empty(at),
                            insert: "sync ".into(),
                            file: Some(c.file.clone()),
                        }],
                    );
                }
                out.push(d);
            }
            Some(_) => continue,
        }
        standing.push(s.clone());
    }
    (out, standing)
}

/// Check `text` (the file `path`) against `components` of mod `mod_id`. `scripts`
/// gives a script's text by its path in the mod: a fix that adds `sync` edits the
/// var's declaration there [C5].
pub fn check<'t>(
    path: &str,
    text: &str,
    mod_id: &str,
    components: &[UnitSig],
    scripts: &dyn Fn(&str) -> Option<&'t str>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let prefix = format!("{mod_id}:");
    let held = held(mod_id, components);
    if let Some((with, at)) = block_subject(text)
        && with.starts_with(&prefix)
        && !held.iter().any(|(k, _)| *k == with)
    {
        let keys: Vec<String> = held
            .iter()
            .map(|(k, c)| format!("`{k}` (`{}`)", c.name))
            .collect();
        out.push(
            Diagnostic::error(
                "P0601",
                at,
                format!("`{mod_id}` has no block component `{with}`: a screen about a block shows a component its blocks need"),
            )
            .help(if keys.is_empty() {
                "a block keeps a component on its cell when it `needs` one: `needs jar: Jar`".to_string()
            } else {
                format!("the block components of this mod: {}", keys.join(", "))
            })
            .in_file(path),
        );
    }
    let until = until_paths(text);
    for (bound, range) in bound_paths(text) {
        let Some(Named {
            component_path,
            comp,
            var,
            list,
        }) = named(&bound, &prefix)
        else {
            continue;
        };
        let var = var.as_deref();
        let Some(c) = component_named(&comp, &prefix, components, &held) else {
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
        // A `sync(owner)` var reaches its owner only: the reader under `me`, or under a
        // team the reader is a member of [C5, Q4].
        if let Some((_, v)) = c.var(var)
            && v.audience == Audience::Owner
            && c.client.is_none()
            && let Some(other) = not_the_readers(&component_path)
        {
            out.push(
                Diagnostic::warning(
                    "P0626",
                    range,
                    format!(
                        "`{}.{var}` is `sync(owner)`, so only its owner sees this: under `{other}`, a player who doesn't own it sees nothing",
                        c.name
                    ),
                )
                .help("bind it under `me`, or make it `sync` for everyone who can see its entity")
                .in_file(path),
            );
        }
        match c.var(var) {
            None => out.push(
                Diagnostic::error("P0602", range, format!("`{}` has no var `{var}`", c.name))
                    .in_file(path),
            ),
            // Client code's vars are on this machine: its HUD shows them.
            Some((_, v)) if v.audience == Audience::Server && c.client.is_none() => {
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
            // A countdown shows the time left until a moment: only a `Moment` (or a
            // `Moment?`) is one [screens-text-1 E4].
            Some((_, v))
                if until.contains(&range.start)
                    && v.ty != Ty::Moment
                    && v.ty.inner() != Some(Ty::Moment) =>
            {
                out.push(
                    Diagnostic::error(
                        "P0605",
                        range,
                        format!(
                            "`Until` shows the time left until a `Moment`; `{}.{var}` is {}",
                            c.name,
                            v.ty.a()
                        ),
                    )
                    .help("count down to a `sync var` of type `Moment`, set from `world.now()` plus a time")
                    .in_file(path),
                );
            }
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
#[path = "../tests/src/screens_test.rs"]
mod tests;

// ---- Screens opened from scripts [C5, P6; items-screens-1] ------------------------------

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, Module, Operand, ValTy};

use crate::glue::{Glue, fill};

/// A screen call of a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCall {
    /// `player.open_screen(@s, on:)`.
    Open,
    /// `player.close_screen(@s)`.
    Close,
    /// `player.has_screen_open(@s)`.
    IsOpen,
    /// `team.open_screen(@s, on:)`.
    OpenTeam,
    /// `world.open_screen(@s, on:)`.
    OpenWorld,
    /// `player.open_screen(@s, on: block)` in a block's code [screens-text-1].
    OpenBlock,
}

impl ScreenCall {
    pub fn of_target(target: &str) -> Option<Self> {
        Some(match target {
            "guest:screen.open" => Self::Open,
            "guest:screen.close" => Self::Close,
            "guest:screen.is_open" => Self::IsOpen,
            "guest:screen.open_team" => Self::OpenTeam,
            "guest:screen.open_world" => Self::OpenWorld,
            "guest:screen.open_block" => Self::OpenBlock,
            _ => return None,
        })
    }

    /// Its glue, in client code or not.
    pub fn glue(self, client: bool) -> &'static str {
        match (self, client) {
            (Self::Open, true) => OPEN_HERE,
            (Self::Close, true) => CLOSE_HERE,
            (Self::Open, false) => OPEN,
            (Self::Close, false) => CLOSE,
            (Self::IsOpen, true) => IS_OPEN_HERE,
            (Self::IsOpen, false) => IS_OPEN,
            (Self::OpenTeam, _) => OPEN_TEAM,
            (Self::OpenWorld, _) => OPEN_WORLD,
            (Self::OpenBlock, _) => OPEN_BLOCK,
        }
    }
}

/// `open(player…, key, len, some, entity, id, subject)`: `screens.open`.
pub const OPEN: &str = "patina.screen.open";
/// `open_team(team, key, len, some, entity, id, subject)`: `screens.open-for` a team.
pub const OPEN_TEAM: &str = "patina.screen.open_team";
/// `open_world(key, len, some, entity, id, subject)`: `screens.open-for` the world.
pub const OPEN_WORLD: &str = "patina.screen.open_world";
/// `close(player…, key, len)`: `screens.close`.
pub const CLOSE: &str = "patina.screen.close";
/// `is_open(player…, key, len) -> bool`: `screens.is-open`.
pub const IS_OPEN: &str = "patina.screen.is_open";
/// `open_here(player…, key, len, some, entity, id, subject)`: `screens.open-local`.
pub const OPEN_HERE: &str = "patina.screen.open_here";
/// `close_here(player…, key, len)`: `screens.close-local`.
pub const CLOSE_HERE: &str = "patina.screen.close_here";
/// `is_open_here(player…, key, len) -> bool`: `screens.is-open-local`, whether this
/// machine has the screen open.
pub const IS_OPEN_HERE: &str = "patina.screen.is_open_here";
/// `open_block(player…, key, len)`: `screens.open` about the run's block, its world and
/// cell [screens-text-1].
pub const OPEN_BLOCK: &str = "patina.screen.open_block";

/// Every screen glue function, by name.
pub const GLUE: &[&str] = &[
    OPEN,
    OPEN_TEAM,
    OPEN_WORLD,
    CLOSE,
    IS_OPEN,
    OPEN_HERE,
    CLOSE_HERE,
    IS_OPEN_HERE,
    OPEN_BLOCK,
];

/// What the opening call is about, from the subject's place
/// (`dialect::forms::screens::SCREEN_SUBJECTS`): the WIT `screen-subject`'s cases.
const SUBJECT_CASES: &[&str] = &["me", "world", "realm", "experience", "entity", "team"];
/// The place of an entity's subject, and a team's.
const ENTITY: i64 = 4;
const TEAM: i64 = 5;

impl Glue<'_> {
    /// The flat values of `screen-subject` (parameter `subject` of `func`) for
    /// subject `place`, with `id` for an entity's or a team's.
    fn screen_subject(
        &self,
        b: &mut FnBuilder,
        func: &(String, String),
        place: Local,
        id: Local,
    ) -> Result<Vec<Operand>, String> {
        let ty = self.types.param_of(&func.0, &func.1, "subject")?;
        let flat = self.types.flat(&ty)?;
        let disc = b.set(ValTy::I32, Expr::Op(i32c(0)));
        for (k, name) in SUBJECT_CASES.iter().enumerate() {
            let case = self.types.case(&ty, name)? as i32;
            let is = b.bin64(BinOp::Eq, l(place), i64c(k as i64));
            b.if_(l(is), |b| b.assign(disc, Expr::Op(i32c(case))));
        }
        let payload = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let entity = b.bin64(BinOp::Eq, l(place), i64c(ENTITY));
        let team = b.bin64(BinOp::Eq, l(place), i64c(TEAM));
        let either = b.bin32(BinOp::Or, l(entity), l(team));
        b.if_(l(either), |b| b.assign(payload, Expr::Op(l(id))));
        Ok(fill(vec![l(disc), l(payload)], &flat))
    }

    /// A screen about an entity given none fails the run in words.
    fn screen_needs_entity(b: &mut FnBuilder, m: &mut Module, place: Local, some: Local) {
        let words = "the screen is about an entity, and none was given";
        let d = m.data(words.as_bytes().to_vec());
        let entity = b.bin64(BinOp::Eq, l(place), i64c(ENTITY));
        let none = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(some));
        let missing = b.bin32(BinOp::And, l(entity), l(none));
        b.if_(l(missing), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(words.len() as i32)],
                &[],
            );
        });
    }

    /// The glue function `name` of [`GLUE`].
    pub(crate) fn screen_fn(&self, m: &mut Module, name: &str) -> Result<Function, String> {
        let player = [ValTy::I64; 5];
        let opening = [
            ValTy::I32,
            ValTy::I32,
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I64,
        ];
        let (member, params, results): (&str, Vec<ValTy>, Vec<ValTy>) = match name {
            OPEN => ("open", [&player[..], &opening[..]].concat(), vec![]),
            OPEN_BLOCK => ("open", [&player[..], &[ValTy::I32; 2][..]].concat(), vec![]),
            OPEN_HERE => ("open_local", [&player[..], &opening[..]].concat(), vec![]),
            OPEN_TEAM => (
                "open_for",
                [&[ValTy::I64][..], &opening[..]].concat(),
                vec![],
            ),
            OPEN_WORLD => ("open_for", opening.to_vec(), vec![]),
            CLOSE => (
                "close",
                [&player[..], &[ValTy::I32; 2][..]].concat(),
                vec![],
            ),
            CLOSE_HERE => (
                "close_local",
                [&player[..], &[ValTy::I32; 2][..]].concat(),
                vec![],
            ),
            IS_OPEN => (
                "is_open",
                [&player[..], &[ValTy::I32; 2][..]].concat(),
                vec![ValTy::I32],
            ),
            IS_OPEN_HERE => (
                "is_open_local",
                [&player[..], &[ValTy::I32; 2][..]].concat(),
                vec![ValTy::I32],
            ),
            other => return Err(format!("`{other}` is no screen glue")),
        };
        let func = self.host_fn("Screen", member)?;
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let ret = self.types.result_of(&func.0, &func.1)?;
        let mut b = FnBuilder::new(name, params.clone(), results);
        let v: Vec<Local> = (0..params.len()).map(|i| b.param(i)).collect();
        // The player's lasting id, and the screen's key.
        let (high, low) = (v[1], v[2]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        match name {
            OPEN | OPEN_HERE => {
                let (key, len, some, handle, id, place) = (v[5], v[6], v[7], v[8], v[9], v[10]);
                Self::screen_needs_entity(&mut b, m, place, some);
                // On a client an entity is this machine's handle.
                let which = if name == OPEN_HERE { handle } else { id };
                let subject = self.screen_subject(&mut b, &func, place, which)?;
                let mut args = Vec::new();
                if name == OPEN {
                    args.extend([l(high), l(low)]);
                }
                args.extend([l(key), l(len)]);
                args.extend(subject);
                args.push(l(rp));
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                self.refuse_unless_ok(&mut b, m, &ret, rp, "the screen was not opened")?;
                b.ret(vec![]);
            }
            OPEN_BLOCK => {
                // `block(screen-block { space, pos })`: the run's world and cell.
                let (key, len) = (v[5], v[6]);
                let ty = self.types.param_of(&func.0, &func.1, "subject")?;
                let flat = self.types.flat(&ty)?;
                let case = self.types.case(&ty, "block")? as i32;
                let (hi, lo) = self.run_space(m, &mut b);
                let [x, y, z] = self.run_cell(m, &mut b);
                let mut args = vec![l(high), l(low), l(key), l(len)];
                args.extend(fill(
                    vec![i32c(case), l(hi), l(lo), l(x), l(y), l(z)],
                    &flat,
                ));
                args.push(l(rp));
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                self.refuse_unless_ok(&mut b, m, &ret, rp, "the screen was not opened")?;
                b.ret(vec![]);
            }
            OPEN_TEAM | OPEN_WORLD => {
                let at = if name == OPEN_TEAM { 1 } else { 0 };
                let (key, len, some, id, place) =
                    (v[at], v[at + 1], v[at + 2], v[at + 4], v[at + 5]);
                Self::screen_needs_entity(&mut b, m, place, some);
                let to_ty = self.types.param_of(&func.0, &func.1, "to")?;
                let to_flat = self.types.flat(&to_ty)?;
                let to = if name == OPEN_TEAM {
                    let case = self.types.case(&to_ty, "team")? as i32;
                    fill(vec![i32c(case), l(v[0])], &to_flat)
                } else {
                    let case = self.types.case(&to_ty, "space")? as i32;
                    let (hi, lo) = self.run_space(m, &mut b);
                    fill(vec![i32c(case), l(hi), l(lo)], &to_flat)
                };
                // A team's screen is about the team it opens for.
                let about = if name == OPEN_TEAM {
                    let a = b.set(ValTy::I64, Expr::Op(l(id)));
                    let team = b.bin64(BinOp::Eq, l(place), i64c(TEAM));
                    b.if_(l(team), |b| b.assign(a, Expr::Op(l(v[0]))));
                    a
                } else {
                    id
                };
                let subject = self.screen_subject(&mut b, &func, place, about)?;
                let mut args = to;
                args.extend([l(key), l(len)]);
                args.extend(subject);
                args.push(l(rp));
                self.checked_read(&sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee,
                    args,
                    results: vec![],
                });
                b.ret(vec![]);
            }
            CLOSE | IS_OPEN => {
                let (key, len) = (v[5], v[6]);
                let args = vec![l(high), l(low), l(key), l(len)];
                self.checked_read(&sig, &args, &b)?;
                let r = b.call(callee, args, &[ValTy::I32]);
                if name == IS_OPEN {
                    b.ret(vec![l(r[0])]);
                } else {
                    b.ret(vec![]);
                }
            }
            _ => {
                // CLOSE_HERE and IS_OPEN_HERE: this machine's own, by the key alone.
                let (key, len) = (v[5], v[6]);
                let args = vec![l(key), l(len)];
                self.checked_read(&sig, &args, &b)?;
                let r = b.call(callee, args, &[ValTy::I32]);
                if name == IS_OPEN_HERE {
                    b.ret(vec![l(r[0])]);
                } else {
                    b.ret(vec![]);
                }
            }
        }
        Ok(b.finish())
    }
}

// ---- A screen's close heard [C5; items-screens-1] -------------------------------------

/// A component's `on screen_closed(player:, screen:)`.
pub struct CloseDispatch<'a> {
    pub component: usize,
    pub handler: &'a patina_sema::HandlerSig,
    pub label: u32,
    /// The components a run of it reaches.
    pub reach: Vec<usize>,
}

/// `patina.screen_closed.<Component>(bundle, target, target_id, peer, high, low, key,
/// len)`: the component's handler on the entity, in a nested run of its own.
pub fn close_name(component: &str) -> String {
    format!("patina.screen_closed.{component}")
}

impl Glue<'_> {
    /// [`close_name`] for `d`: nothing unless the entity carries what the run reaches;
    /// else the handler, given as many of the player and the screen's key as it names.
    pub(crate) fn close_fn(
        &self,
        m: &mut Module,
        d: &CloseDispatch<'_>,
        frames: &[crate::glue::Frame<'_>],
    ) -> Result<Function, String> {
        let v = &self.resolved.version;
        let journal = format!("manifold:core/journal@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        let fr = &frames[d.component];
        let mut b = FnBuilder::new(
            close_name(&fr.component.name),
            vec![
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![],
        );
        let (bundle, target, target_id) = (b.param(0), b.param(1), b.param(2));
        let (peer, high, low) = (b.param(3), b.param(4), b.param(5));
        let (key, len) = (b.param(6), b.param(7));
        for &c in &d.reach {
            let present = self.carries(&mut b, frames, c, l(bundle), l(target));
            let absent = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(present));
            b.if_(l(absent), |b| b.ret(vec![]));
        }
        // The player, as they are now: their body, when they are here.
        let found = b.call_fn(
            patina_ir::lower::task_rt::PLAYER_AGAIN,
            vec![l(high), l(low)],
            &[ValTy::I64, ValTy::I64, ValTy::I64],
        );
        b.call(begin, vec![], &[ValTy::I32]);
        b.emit(Inst::Call {
            callee: enter,
            args: vec![i32c(d.label as i32), i64c(0)],
            results: vec![],
        });
        let ctx = self.open_frames(&mut b, frames, &d.reach, l(bundle), l(target));
        let mut args = vec![l(ctx), l(target), l(target_id)];
        if !d.handler.params.is_empty() {
            args.extend([l(peer), l(high), l(low), l(found[1]), l(found[2])]);
        }
        if d.handler.params.len() > 1 {
            args.extend([l(key), l(len)]);
        }
        b.call_fn(&d.handler.qualified, args, &[]);
        Self::flush_frames(&mut b, ctx);
        b.emit(Inst::Call {
            callee: leave,
            args: vec![i64c(0)],
            results: vec![],
        });
        b.call(commit, vec![], &[ValTy::I32]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// A `HostEvent::ScreenClosed` record at `p`, read field by field, heard by the
    /// mod's components on what the screen was about: the subject (an entity's or a
    /// team's lasting id, or a realm's carrier's, `realm_screen_closed`), else the
    /// world's carrier for a screen the mod knows is the world's, else the player's
    /// body (a screen about them, or about the experience) [C5; the owner's decision
    /// for realms, 2026-12-05].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn closed_record(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        bundle: Local,
        closes: &[CloseDispatch<'_>],
        frames: &[crate::glue::Frame<'_>],
        skips: &mut patina_link::codec::Skips<'_>,
        names: &[(patina_ir::DataId, usize)],
    ) -> Result<(), String> {
        use patina_link::codec::{read_varint, read_varint32};
        let (mut peer, mut player, mut subject, mut screen) = (None, None, None, None);
        for f in fields {
            match f.name.as_str() {
                "peer" => peer = Some(read_varint(b, p)),
                "player" => {
                    let high = crate::requests::read_be64(b, p);
                    let low = crate::requests::read_be64(b, p);
                    player = Some((high, low));
                }
                "screen" => {
                    let n = read_varint32(b, p);
                    let at = b.set(ValTy::I32, Expr::Op(l(p)));
                    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                    screen = Some((at, n));
                }
                "subject" => subject = Some(read_varint(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (Some(peer), Some((high, low)), Some(subject), Some((at, n))) =
            (peer, player, subject, screen)
        else {
            return Err("a screen's close lacks one of its fields".into());
        };
        let target = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let id = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let some = b.bin64(BinOp::Ne, l(subject), i64c(0));
        b.if_else(
            l(some),
            |b| {
                let t = b.call_fn(
                    patina_ir::lower::task_rt::AGAIN,
                    vec![l(subject)],
                    &[ValTy::I64],
                )[0];
                let gone = b.bin64(BinOp::Eq, l(t), i64c(patina_ir::lower::task_rt::GONE));
                let here = b.un(patina_ir::UnOp::Eqz, ValTy::I32, l(gone));
                b.if_(l(here), |b| {
                    b.assign(target, Expr::Op(l(t)));
                    b.assign(id, Expr::Op(l(subject)));
                });
            },
            |b| {
                let world = b.set(ValTy::I32, Expr::Op(i32c(0)));
                for (d, len) in names {
                    let same = b.call_fn(
                        patina_ir::runtime::STR_EQ,
                        vec![l(at), l(n), Operand::Data(*d), i32c(*len as i32)],
                        &[ValTy::I32],
                    )[0];
                    b.assign(world, Expr::Bin(BinOp::Or, ValTy::I32, l(world), l(same)));
                }
                b.if_else(
                    l(world),
                    |b| {
                        let c = b.call_fn(
                            crate::world::WORLD_CARRIER,
                            vec![],
                            &[ValTy::I64, ValTy::I64],
                        );
                        b.assign(target, Expr::Op(l(c[0])));
                        b.assign(id, Expr::Op(l(c[1])));
                    },
                    |b| {
                        let found = b.call_fn(
                            patina_ir::lower::task_rt::PLAYER_AGAIN,
                            vec![l(high), l(low)],
                            &[ValTy::I64, ValTy::I64, ValTy::I64],
                        );
                        b.assign(target, Expr::Op(l(found[1])));
                        b.assign(id, Expr::Op(l(found[2])));
                    },
                );
            },
        );
        let there = b.bin64(BinOp::Ne, l(target), i64c(0));
        b.if_(l(there), |b| {
            for d in closes {
                b.call_fn(
                    &close_name(&frames[d.component].component.name),
                    vec![
                        l(bundle),
                        l(target),
                        l(id),
                        l(peer),
                        l(high),
                        l(low),
                        l(at),
                        l(n),
                    ],
                    &[],
                );
            }
        });
        Ok(())
    }
}
