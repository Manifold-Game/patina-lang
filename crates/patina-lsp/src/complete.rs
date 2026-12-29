//! Completion and signature help (spec, milestone 2).
//!
//! What the cursor is completing is read from the text ([`context`]): a member after
//! `receiver.`, a case after a bare `.`, an asset key after `@`, an event after `on`,
//! or a name. The receiver's type comes from a check of the mod in which the
//! receiver's text is a local of its own ([`PROBE`]): code being typed rarely parses,
//! and the checker types only what does. The server runs that check
//! ([`crate::server`]); this module reads its [`Analysis`].
//!
//! - **Members** by the receiver's type: a unit's vars, settings and functions;
//!   the host's members on a type (an entity's on a player's body), and the
//!   units an entity can carry; a struct's fields and the functions an `extend`
//!   gives it; a trait's functions; a list's. Only what the code at the cursor may
//!   call: a brush's members (`edit`, `area.scatter`) in a brush, a gizmo's
//!   (`handle`) in a gizmo, and in a brush only what the editor's sandbox has [E1].
//! - **Cases** of an enum where the type is known: in a match arm, an argument, after
//!   `==`, `!=` or `=`, after the enum's name (`Axis.`).
//! - **Asset keys** from the catalog, of the kind the argument takes when it is known.
//! - **Events** after `on`: the host's, and those of the units a unit
//!   needs (`hinge.opened`); in editor code its one event (a brush's `stroke`, a
//!   gizmo's `draw`), which no other code hears.
//! - **Names** in scope: the body's locals declared above the cursor, the
//!   unit's members, the host's functions, the types.
//! - **Signature help**: the call around the cursor, its parameters and which one
//!   the cursor is in (by position, or by its label).

use patina_backend::BodyRef;
use patina_db::Analysis;
use patina_sema::dialect::Offer;
use patina_sema::kinds::KindClass;
use patina_sema::prelude::HostMember;
use patina_sema::thir::StrOp;
use patina_sema::{Names, Ty, UnitSig};
use serde_json::{Value, json};

use crate::nav::{self, cases_of, holds};

/// The local a speculative check binds the receiver's text to.
pub const PROBE: &str = "patina_complete";

/// The protocol's kinds of completion item.
pub mod kind {
    pub const METHOD: u8 = 2;
    pub const FUNCTION: u8 = 3;
    pub const FIELD: u8 = 5;
    pub const VARIABLE: u8 = 6;
    pub const CLASS: u8 = 7;
    pub const INTERFACE: u8 = 8;
    pub const MODULE: u8 = 9;
    pub const PROPERTY: u8 = 10;
    pub const VALUE: u8 = 12;
    pub const ENUM: u8 = 13;
    pub const ENUM_MEMBER: u8 = 20;
    pub const CONSTANT: u8 = 21;
    pub const STRUCT: u8 = 22;
    pub const EVENT: u8 = 23;
    pub const KEYWORD: u8 = 14;
}

/// One completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub kind: u8,
    /// Its signature or type.
    pub detail: String,
    pub doc: Option<String>,
}

impl Item {
    /// An item of `kind` ([`kind`]) labelled `label`, with its signature or type.
    pub fn new(label: impl Into<String>, kind: u8, detail: impl Into<String>) -> Self {
        Item {
            label: label.into(),
            kind,
            detail: detail.into(),
            doc: None,
        }
    }

    /// The item, with its doc.
    pub fn doc(mut self, doc: Option<String>) -> Self {
        self.doc = doc.filter(|d| !d.is_empty());
        self
    }
}

/// What the cursor is completing. Each holds where the word being typed starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Context {
    /// `receiver.na`: the receiver's text is `recv`.
    Member { recv: (u32, u32), from: u32 },
    /// `.na` with nothing before the dot: a case of the type the place wants.
    Case { dot: u32, from: u32 },
    /// `@base:wh`: an asset key (the word starts after the `@`).
    Asset { from: u32 },
    /// `on us`: an event a handler can hear.
    Event { from: u32 },
    /// `if mod be`: one of the mod's dependencies [X5; crossmod-1 O].
    Dependency { from: u32 },
    /// `na`: a name in scope.
    Name { from: u32 },
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Where the word ending at `end` starts.
fn word_start(text: &[u8], end: usize) -> usize {
    let mut i = end;
    while i > 0 && is_word(text[i - 1]) {
        i -= 1;
    }
    i
}

/// The start of the bracketed group `text[..end]` ends with (`(…)`, `[…]`), or
/// `None` when it doesn't close one. Strings inside are skipped.
fn group_start(text: &[u8], end: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = end;
    while i > 0 {
        i -= 1;
        match text[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            b'"' => {
                // Back to the opening quote.
                i = text[..i].iter().rposition(|&c| c == b'"')?;
            }
            b'\n' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// Where the expression `text[..end]` ends with starts: a chain of names, calls,
/// indexes and `.`/`?.` steps (`player.inventory`, `foes.first`, `listings[id]`).
pub fn receiver_start(text: &str, end: u32) -> Option<u32> {
    let b = text.as_bytes();
    let end = end as usize;
    let mut i = end;
    loop {
        // Calls and indexes on what is to their left: `f(x)`, `list[i]`.
        while i > 0 && matches!(b[i - 1], b')' | b']') {
            i = group_start(b, i)?;
        }
        // The name they are on (none for a group of its own: `(a + b)`).
        i = word_start(b, i);
        // A further step to the left: `a.b`, `a?.b`.
        if i > 0 && b[i - 1] == b'.' {
            let before = if i > 1 && b[i - 2] == b'?' {
                i - 2
            } else {
                i - 1
            };
            if before > 0 && (is_word(b[before - 1]) || matches!(b[before - 1], b')' | b']')) {
                i = before;
                continue;
            }
        }
        return (i < end).then_some(i as u32);
    }
}

/// What the cursor at `offset` is completing, or `None` inside a comment or a
/// string.
pub fn context(text: &str, offset: u32) -> Option<Context> {
    let b = text.as_bytes();
    let at = offset as usize;
    if at > b.len() || in_comment_or_string(text, at) {
        return None;
    }
    // An asset key: `@` and the key's characters.
    let mut k = at;
    while k > 0 && (is_word(b[k - 1]) || matches!(b[k - 1], b':' | b'/' | b'-')) {
        k -= 1;
    }
    if k > 0 && b[k - 1] == b'@' {
        return Some(Context::Asset { from: k as u32 });
    }
    let from = word_start(b, at);
    if from > 0 && b[from - 1] == b'.' {
        let dot = from - 1;
        let end = if dot > 0 && b[dot - 1] == b'?' {
            dot - 1
        } else {
            dot
        };
        let glued = end > 0 && (is_word(b[end - 1]) || matches!(b[end - 1], b')' | b']'));
        if glued && let Some(start) = receiver_start(text, end as u32) {
            return Some(Context::Member {
                recv: (start, end as u32),
                from: from as u32,
            });
        }
        return Some(Context::Case {
            dot: dot as u32,
            from: from as u32,
        });
    }
    // `on ` at the start of a member.
    let line = text[..from].rfind('\n').map_or(0, |i| i + 1);
    if text[line..from].trim() == "on" {
        return Some(Context::Event { from: from as u32 });
    }
    // `if mod ` (an `else if mod ` too): the word after `mod`.
    let before = text[line..from].trim_end();
    if from > line
        && b[from - 1].is_ascii_whitespace()
        && before.ends_with("mod")
        && before.strip_suffix("mod").is_some_and(|r| {
            let head = r.trim_end();
            r.ends_with(char::is_whitespace) && (head.trim_start() == "if" || head.ends_with(" if"))
        })
    {
        return Some(Context::Dependency { from: from as u32 });
    }
    Some(Context::Name { from: from as u32 })
}

/// What `if mod` may name: each dependency under `[deps]`, an optional one first, as
/// written in a script (`-` as `_`) [X5; crossmod-1 O]. A required one is offered too,
/// saying its block always runs (P0623).
pub fn dependencies(a: &Analysis) -> Vec<Item> {
    let p = &a.prelude;
    let mut deps: Vec<&String> = p.deps.iter().collect();
    deps.sort_by_key(|d| (!p.optional.contains(*d), (*d).clone()));
    deps.into_iter()
        .map(|d| {
            let detail = if p.optional.contains(d) {
                format!("optional dependency `{d}`")
            } else {
                format!("required dependency `{d}`: always loaded, so its block always runs")
            };
            Item::new(d.replace('-', "_"), kind::MODULE, detail)
        })
        .collect()
}

/// Whether `at` is inside a `//` comment or a string literal's text on its line. The
/// code in a `{…}` of text is code, in the tree as any code is, so it completes as any
/// code does (FL C33); a literal inside that code is text again.
fn in_comment_or_string(text: &str, at: usize) -> bool {
    /// What stands open: text, or an interpolation's code with the `{` open in it.
    enum Open {
        Text,
        Code(usize),
    }
    let line = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let mut open: Vec<Open> = Vec::new();
    let b = text.as_bytes();
    let mut i = line;
    while i < at {
        match open.last_mut() {
            Some(Open::Text) => match b[i] {
                b'\\' => i += 1,
                b'"' => {
                    open.pop();
                }
                b'{' => open.push(Open::Code(0)),
                _ => {}
            },
            code => match b[i] {
                b'"' => open.push(Open::Text),
                b'/' if b.get(i + 1) == Some(&b'/') => return true,
                b'{' => {
                    if let Some(Open::Code(braces)) = code {
                        *braces += 1;
                    }
                }
                b'}' => match code {
                    Some(Open::Code(0)) => {
                        open.pop();
                    }
                    Some(Open::Code(braces)) => *braces -= 1,
                    _ => {}
                },
                _ => {}
            },
        }
        i += 1;
    }
    matches!(open.last(), Some(Open::Text))
}

/// The members a value of type `ty` has, that code of unit `code` (`None` for a
/// struct's or a file's functions) may call.
pub fn members(a: &Analysis, ty: Ty, code: Option<&UnitSig>) -> Vec<Item> {
    let cx = a.names();
    let mut out = Vec::new();
    let ty = ty.inner().unwrap_or(ty);
    if ty.is_error() {
        return out;
    }
    match ty {
        Ty::Needed(c) | Ty::Remote(c) => {
            if let Some(c) = a.units.get(c as usize) {
                unit_members(a, c, &mut out);
            }
        }
        Ty::Struct(s) => {
            for (n, t) in &s.fields {
                out.push(Item::new(
                    n.clone(),
                    kind::FIELD,
                    format!("{}.{n}: {}", s.name, t.name(&cx)),
                ));
            }
            // The functions an `extend` (or the struct) gives it.
            for c in a.units.iter().filter(|c| c.name == s.name) {
                fns_of(a, c, &mut out);
            }
            // A `unique struct`'s value is spent with `destroy()`, unless its own type
            // has a function of that name [A6; lang-core-4].
            if s.unique && !out.iter().any(|i| i.label == "destroy") {
                out.push(
                    Item::new("destroy", kind::METHOD, format!("fn {}.destroy()", s.name))
                        .doc(Some(nav::DESTROY_DOC.into())),
                );
            }
        }
        Ty::Trait(t) | Ty::Thing(t) => {
            if let Some(tr) = a.prelude.traits.get(t as usize) {
                for f in &tr.fns {
                    let params: Vec<String> = f
                        .params
                        .iter()
                        .map(|(n, ty)| format!("{n}: {}", ty.name(&cx)))
                        .collect();
                    out.push(
                        Item::new(
                            f.name.clone(),
                            kind::METHOD,
                            format!("fn {}.{}({})", tr.name, f.name, params.join(", ")),
                        )
                        .doc(f.doc.clone()),
                    );
                }
                // A value of a trait structs offer: its struct's names, today's first,
                // unless the trait promises a function of that name [Q7; versioning-1].
                if matches!(ty, Ty::Trait(_)) && tr.fns.iter().all(|f| f.name != "names") {
                    out.push(
                        Item::new("names", kind::FIELD, format!("{}.names: [string]", tr.name))
                            .doc(Some(nav::TRAIT_NAMES_DOC.into())),
                    );
                }
            }
        }
        // What a list and a map are asked, and how a `var` one changes, as hover
        // says them [T3, A5; lang-core-2].
        Ty::List(item) => {
            let ops = nav::list_ops(&ty.name(&cx), &item.name(&cx));
            out.extend(ops.into_iter().map(op_item));
        }
        Ty::Map(kv) => {
            let ops = nav::map_ops(&ty.name(&cx), &kv.0.name(&cx), &kv.1.name(&cx));
            out.extend(ops.into_iter().map(op_item));
        }
        // The standard library's string operations (C02), as hover shows them.
        Ty::Str => {
            for op in StrOp::ALL {
                let k = if op.is_property() {
                    kind::PROPERTY
                } else {
                    kind::METHOD
                };
                out.push(Item::new(op.name(), k, op.signature()).doc(Some(op.doc().into())));
            }
        }
        _ => {}
    }
    // The host's members on the type, and on what it stands for: a player's body
    // and a placed thing are entities.
    let host = |r: Ty| r == ty || (r.is_carrier() && ty.fits(r));
    for m in a.prelude.members.iter().filter(|m| {
        host(m.receiver)
            && offers(a, code, Offer::Member(m))
            && a.prelude.surface.written_as(&m.name).is_none()
    }) {
        let k = match m.kind {
            patina_sema::prelude::MemberKind::Fn => kind::METHOD,
            patina_sema::prelude::MemberKind::Let | patina_sema::prelude::MemberKind::Set => {
                kind::PROPERTY
            }
        };
        out.push(Item::new(m.name.clone(), k, nav::host_sig(m, &cx)).doc(Some(m.doc.clone())));
    }
    // The units an entity can carry: `player.CoinPurse`.
    if ty.fits(a.prelude.carrier()) {
        for c in a.units.iter().filter(|c| c.is_attached()) {
            out.push(Item::new(
                c.name.clone(),
                kind::CLASS,
                format!(
                    "{} {}",
                    nav::kind_word(&a.prelude.surface, &c.holder),
                    c.name
                ),
            ));
        }
    }
    // The items the player at this machine holds, in client code: `me.Wand`
    // [items-1, R12.3].
    if ty.is_narrowed() {
        for c in a
            .units
            .iter()
            .filter(|c| c.is(KindClass::PerHandleWithState))
        {
            out.push(Item::new(
                c.name.clone(),
                kind::CLASS,
                format!(
                    "{} {}? ({}: the one this machine's player holds)",
                    c.noun(&a.prelude),
                    c.name,
                    a.prelude.words().noun("local code")
                ),
            ));
        }
    }
    dedupe(out)
}

/// A list's or a map's operation as a completion item.
fn op_item(op: nav::Op) -> Item {
    let k = if op.property {
        kind::PROPERTY
    } else {
        kind::METHOD
    };
    Item::new(op.name, k, op.sig).doc(Some(op.doc.into()))
}

fn unit_members(a: &Analysis, c: &UnitSig, out: &mut Vec<Item>) {
    let cx = a.names();
    // What the host's rules let the unit's code read of its own (Manifold's gizmo
    // reads its unit's settings and not its vars, P0959, nor a setting that
    // names an asset, P0969) [rung 18].
    for v in c.vars.iter().filter(|v| offers(a, Some(c), Offer::Var(v))) {
        out.push(
            Item::new(
                v.name.clone(),
                kind::FIELD,
                nav::var_sig(v, &cx, &a.prelude.surface),
            )
            .doc(nav::member_doc(a, &c.file, v.name_range)),
        );
    }
    for s in c
        .settings
        .iter()
        .filter(|s| offers(a, Some(c), Offer::Setting(s)))
    {
        out.push(
            Item::new(s.name.clone(), kind::CONSTANT, nav::setting_sig(s, &cx))
                .doc(nav::setting_doc(c, s, &a.prelude.surface)),
        );
    }
    fns_of(a, c, out);
}

fn fns_of(a: &Analysis, c: &UnitSig, out: &mut Vec<Item>) {
    let cx = a.names();
    for f in c.fns.iter().filter(|f| nav::written(f)) {
        out.push(
            Item::new(
                f.name.clone(),
                kind::METHOD,
                nav::fn_sig(&a.prelude, c, f, &cx),
            )
            .doc(nav::fn_doc(a, c, f)),
        );
    }
}

/// One item per label: the first of each.
fn dedupe(items: Vec<Item>) -> Vec<Item> {
    let mut seen = std::collections::BTreeSet::new();
    items
        .into_iter()
        .filter(|i| seen.insert(i.label.clone()))
        .collect()
}

/// The cases of an enum type: `ty`'s, when it is one.
pub fn cases(a: &Analysis, ty: Ty) -> Vec<Item> {
    let Some((name, cases)) = cases_of(a, ty) else {
        return Vec::new();
    };
    let cx = a.names();
    cases
        .into_iter()
        .map(|(case, values)| {
            let detail = if values.is_empty() {
                format!("{name}.{case}")
            } else {
                let v: Vec<String> = values
                    .iter()
                    .map(|(n, t)| format!("{n}: {}", t.name(&cx)))
                    .collect();
                format!("{name}.{case}({})", v.join(", "))
            };
            Item::new(case, kind::ENUM_MEMBER, detail)
        })
        .collect()
}

/// The cases of the enum named `name` (`Axis.`), when it is one.
pub fn type_cases(a: &Analysis, name: &str) -> Option<Vec<Item>> {
    let ty = a.prelude.ty(name)?;
    matches!(ty, Ty::Enum(_) | Ty::Payload(_)).then(|| cases(a, ty))
}

/// The keys of the catalog, of the asset kind `kind` when it is known.
pub fn assets(a: &Analysis, kind: Option<&str>) -> Vec<Item> {
    let mut out: Vec<Item> = a
        .assets
        .iter()
        .filter(|(_, k)| kind.is_none_or(|want| *k == want))
        .map(|(key, k)| Item::new(key, kind::VALUE, format!("{k} @{key}")))
        .collect();
    out.sort_by(|x, y| x.label.cmp(&y.label));
    dedupe(out)
}

/// The asset kind a value of type `ty` names (`Item` is an `item`).
pub fn asset_kind(a: &Analysis, ty: Ty) -> Option<String> {
    let Ty::Host(h) = ty.inner().unwrap_or(ty) else {
        return None;
    };
    a.prelude.types.get(h.id as usize)?.asset_kind.clone()
}

/// The unit whose body holds `offset` in the file `rel`.
pub fn unit_at<'a>(a: &'a Analysis, rel: &str, offset: u32) -> Option<&'a UnitSig> {
    a.bodies
        .iter()
        .filter(|(_, _, b, f)| f == rel && holds(b.range.cover(b.header), offset))
        .map(|(_, _, b, _)| &a.units[b.unit_index as usize])
        .next()
        .or_else(|| {
            // Between members: the unit around the cursor.
            let tree = &a.files.iter().find(|(p, ..)| p == rel)?.2.tree;
            let sf = patina_syntax::ast::SourceFile::cast(tree)?;
            // The host's declaration around it. One declared for a type (`gizmo for
            // Hinge`) is named for it: its signature's name is the type's, where it
            // is written.
            let name = sf
                .kind_items()
                .find(|k| holds(k.range(), offset))
                .and_then(|k| k.name().or_else(|| k.target()?.name()))?;
            a.units
                .iter()
                .find(|c| c.file == rel && c.name_range == name.range && c.foreign.is_none())
        })
}

/// Whether completion offers `offer` in code of unit `code`: the host's rules
/// ([`patina_sema::dialect::Dialect::offers`]), so completion never offers what the
/// checker would refuse.
fn offers(a: &Analysis, code: Option<&UnitSig>, offer: Offer<'_>) -> bool {
    a.backend.dialect().offers(code, offer)
}

/// The events a handler of the unit around `offset` can hear: the host's, and
/// those of the units it needs (`hinge.opened`). Editor code hears its own
/// event alone, and no other code hears it [E2, E5].
pub fn events(a: &Analysis, rel: &str, offset: u32) -> Vec<Item> {
    let cx = a.names();
    let comp = unit_at(a, rel, offset);
    // A kind that hears one event alone (the profile's `hears.only`), and the events
    // so heard, which no other kind hears.
    let surface = &a.prelude.surface;
    let own = comp
        .and_then(|c| surface.kind(c.kind()?.word(surface)?))
        .and_then(|k| k.hears.only.as_deref());
    let alone: Vec<&str> = surface
        .kinds
        .values()
        .filter_map(|k| k.hears.only.as_deref())
        .collect();
    let hears = |name: &str| match own {
        Some(own) => name == own,
        None => !alone.contains(&name),
    };
    // How the unit's kind hears the host's events (the profile's `hears`): under its
    // prefix by their short names, and the ones it also hears by their full names.
    let kind_hears = comp
        .and_then(|c| surface.kind(c.kind()?.word(surface)?))
        .map(|k| &k.hears);
    let prefix = kind_hears.and_then(|h| h.prefix.as_deref());
    // The name a handler writes for a host event, as the checker finds it
    // (`patina_sema::items`, handler_sig): a kind with a prefix hears its events by
    // their short names (Manifold's block hears `Block.placed` as `placed`) and
    // nothing else but what it also hears; an event a prefix claims is no other
    // kind's [B1, B3]; a unit hears an event of something of the host's it needs
    // through that need (`brain.activity_changed` with `needs brain: Brain`,
    // `mover.arrived`) [H6; creatures-1].
    let written = |name: &str| -> Vec<String> {
        if let Some(prefix) = prefix {
            if kind_hears.is_some_and(|h| h.also.iter().any(|x| x == name)) {
                return vec![name.to_string()];
            }
            return name
                .strip_prefix(prefix)
                .map(|short| vec![short.to_string()])
                .unwrap_or_default();
        }
        if surface.claimed_by_a_prefix(name) {
            return Vec::new();
        }
        match name.split_once('.') {
            Some((of, ev)) if a.prelude.host_ty(of).is_some() => comp
                .map(|c| {
                    c.needs
                        .iter()
                        .filter(|n| {
                            n.unit == of && patina_sema::items::host_part(&a.prelude, &n.unit)
                        })
                        .map(|n| format!("{}.{ev}", n.name))
                        .collect()
                })
                .unwrap_or_default(),
            _ => vec![name.to_string()],
        }
    };
    let mut out: Vec<Item> = Vec::new();
    for e in a.prelude.events.iter().filter(|e| hears(&e.name)) {
        let params: Vec<String> = e
            .params
            .iter()
            .map(|p| format!("{}: {}", p.name, p.ty.name(&cx)))
            .collect();
        for label in written(&e.name) {
            out.push(
                Item::new(
                    label,
                    kind::EVENT,
                    format!("event {}({})", e.name, params.join(", ")),
                )
                .doc(Some(e.doc.clone())),
            );
        }
    }
    if let Some(c) = comp {
        for n in &c.needs {
            let Some(needed) = a.units.iter().find(|x| x.name == n.unit) else {
                continue;
            };
            for e in &needed.events {
                out.push(
                    Item::new(
                        format!("{}.{}", n.name, e.name),
                        kind::EVENT,
                        nav::event_sig(e, &cx),
                    )
                    .doc(nav::member_doc(a, &needed.file, e.name_range)),
                );
            }
        }
        // Its own events, which it may hear itself, and each trait's, heard of whatever
        // offers it. A kind that hears one event alone hears none of them.
        if own.is_none() && prefix.is_none() {
            for e in &c.events {
                out.push(
                    Item::new(e.name.clone(), kind::EVENT, nav::event_sig(e, &cx))
                        .doc(nav::member_doc(a, &c.file, e.name_range)),
                );
            }
            for t in &a.prelude.traits {
                for e in &t.events {
                    let label = format!("{}.{}", t.name, e.name);
                    let detail = format!("event of whatever offers `{}`", t.name);
                    out.push(Item::new(label, kind::EVENT, detail));
                }
            }
        }
    }
    // What a handler hears that is no event: its own start, a timer, and the host's own
    // forms (`tick`).
    if own.is_none() {
        let forms = surface.handler_forms.keys().map(String::as_str);
        let heard = forms.filter(|w| {
            kind_hears.is_none_or(|h| h.forms.is_empty() || h.forms.iter().any(|f| f == w))
        });
        for word in heard {
            out.push(Item::new(word, kind::KEYWORD, "each tick of the host"));
        }
        out.push(Item::new("start", kind::KEYWORD, "once, when it starts"));
        out.push(Item::new(
            "every",
            kind::KEYWORD,
            "again after each stretch of time: `on every 2s`",
        ));
    }
    dedupe(out)
}

/// The names in scope at `offset` in `rel`: the body's locals declared above it, the
/// unit's members, the host's functions and the types.
pub fn names(a: &Analysis, rel: &str, offset: u32) -> Vec<Item> {
    let cx = a.names();
    let mut out = Vec::new();
    // The innermost body around the cursor: its locals above it, nearest first.
    let body = a
        .bodies
        .iter()
        .filter(|(_, which, b, f)| {
            f == rel
                && !matches!(which, BodyRef::Getter(_) | BodyRef::Check(_))
                && holds(b.range.cover(b.header), offset)
        })
        .min_by_key(|(_, _, b, _)| b.range.len());
    if let Some((_, _, b, _)) = body {
        let mut locals: Vec<_> = b
            .locals
            .iter()
            .filter(|l| !l.range.is_empty() && l.range.end <= offset && !l.name.contains('#'))
            .collect();
        locals.sort_by_key(|l| std::cmp::Reverse(l.range.start));
        for l in locals {
            out.push(Item::new(
                l.name.clone(),
                kind::VARIABLE,
                format!("{}: {}", l.name, l.ty.name(&cx)),
            ));
        }
    }
    let comp = unit_at(a, rel, offset);
    if let Some(c) = comp {
        unit_members(a, c, &mut out);
        // The host's functions on the unit's entity, called bare
        // (`play_sound(…)`).
        if c.is_attached() || c.is(KindClass::PerHandle) {
            for m in a.prelude.members.iter().filter(|m| {
                m.receiver.is_carrier() && m.kind == patina_sema::prelude::MemberKind::Fn
            }) {
                out.push(
                    Item::new(m.name.clone(), kind::METHOD, nav::host_sig(m, &cx))
                        .doc(Some(m.doc.clone())),
                );
            }
        }
        for n in &c.needs {
            out.push(Item::new(
                n.name.clone(),
                kind::FIELD,
                format!("needs {}: {}", n.name, n.unit),
            ));
        }
    }
    for m in a
        .prelude
        .globals
        .iter()
        .filter(|m| offers(a, comp, Offer::Member(m)))
    {
        let k = match m.kind {
            patina_sema::prelude::MemberKind::Fn => kind::FUNCTION,
            patina_sema::prelude::MemberKind::Let | patina_sema::prelude::MemberKind::Set => {
                kind::VARIABLE
            }
        };
        out.push(Item::new(m.name.clone(), k, nav::host_sig(m, &cx)).doc(Some(m.doc.clone())));
    }
    // Types: each declared with its kind's word, as the host's surface profile names it.
    for c in a.units.iter().filter(|c| {
        c.is_attached() || c.is(KindClass::PerHandle) || c.is(KindClass::PerHandleWithState)
    }) {
        let word = c
            .kind()
            .and_then(|k| k.word(&a.prelude.surface))
            .unwrap_or_default();
        out.push(Item::new(
            c.name.clone(),
            kind::CLASS,
            format!("{word} {}", c.name),
        ));
    }
    for s in &a.prelude.structs {
        out.push(Item::new(
            s.name.clone(),
            kind::STRUCT,
            format!("struct {}", s.name),
        ));
    }
    for e in &a.prelude.enums {
        out.push(Item::new(
            e.name.clone(),
            kind::ENUM,
            format!("enum {}", e.name),
        ));
    }
    for p in &a.prelude.payloads {
        if let Ty::Payload(p) = p {
            out.push(Item::new(
                p.name.clone(),
                kind::ENUM,
                format!("enum {}", p.name),
            ));
        }
    }
    for t in &a.prelude.traits {
        out.push(Item::new(
            t.name.clone(),
            kind::INTERFACE,
            match t.kind {
                patina_sema::prelude::TraitKind::Value => format!("value trait {}", t.name),
                patina_sema::prelude::TraitKind::Thing => format!("trait {}", t.name),
            },
        ));
    }
    for t in &a.prelude.types {
        out.push(Item::new(
            t.name.clone(),
            kind::CLASS,
            format!("host type {}", t.name),
        ));
    }
    let conserved = a
        .prelude
        .surface
        .kind_words(patina_sema::surface::KindClass::Conserved)
        .next()
        .unwrap_or_default();
    for n in &a.conserved {
        out.push(Item::new(
            n.clone(),
            kind::STRUCT,
            format!("{conserved} {n}"),
        ));
    }
    dedupe(out)
}

/// The type of the `match` around `offset` whose arm patterns the cursor is in.
pub fn matched_type(a: &Analysis, rel: &str, offset: u32) -> Option<Ty> {
    let mut best: Option<(u32, Ty)> = None;
    for (_, _, body, file) in &a.bodies {
        if file != rel || !holds(body.range.cover(body.header), offset) {
            continue;
        }
        patina_sema::thir::walk(&body.stmts, &mut |n| {
            if let patina_sema::thir::Node::Expr(e) = n
                && let patina_sema::thir::ExprKind::Match { scrutinee, .. } = &e.kind
                && holds(e.range, offset)
                && best.is_none_or(|(l, _)| e.range.len() < l)
            {
                best = Some((e.range.len(), arms_type(a, scrutinee)));
            }
            true
        });
    }
    best.map(|(_, t)| t)
}

/// The type a `match`'s `.case` arms name: what the matched call fails with, when it
/// can fail (its success is an arm of its own, `n: int => …`), else the matched
/// value's type [A1; world-fill's `wait world.fill(…)`].
pub(crate) fn arms_type(a: &Analysis, scrutinee: &patina_sema::thir::Expr) -> Ty {
    use patina_sema::thir::{ExprKind, WaitKind};
    let fails = match &scrutinee.kind {
        ExprKind::Call { fails, .. } | ExprKind::RemoteCall { fails, .. } => *fails,
        ExprKind::HostCall { binding, .. } => a.prelude.binding(*binding).and_then(|m| m.fails),
        ExprKind::Wait(w) => match &w.kind {
            WaitKind::Job(call) => match &call.kind {
                ExprKind::HostCall { binding, .. } => {
                    a.prelude.binding(*binding).and_then(|m| m.fails)
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    };
    fails.unwrap_or(scrutinee.ty)
}

/// The type of the local [`PROBE`] in the file `rel` of a speculative check.
pub fn probed(a: &Analysis, rel: &str) -> Option<Ty> {
    a.bodies
        .iter()
        .filter(|(.., f)| f == rel)
        .flat_map(|(_, _, b, _)| &b.locals)
        .find(|l| l.name == PROBE)
        .map(|l| l.ty)
}

/// The JSON of `items`, each replacing the word typed so far (`from..to`).
pub fn items_json(items: &[Item], range: Value) -> Value {
    let list: Vec<Value> = items
        .iter()
        .map(|i| {
            let mut v = json!({
                "label": i.label,
                "kind": i.kind,
                "detail": i.detail,
                "textEdit": { "range": range, "newText": i.label },
            });
            if let Some(d) = &i.doc {
                v["documentation"] = json!({ "kind": "markdown", "value": d });
            }
            v
        })
        .collect();
    json!({ "isIncomplete": false, "items": list })
}

/// A call the cursor is in the arguments of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The receiver's text, when the call is on one (`player.give(`).
    pub recv: Option<(u32, u32)>,
    /// The function's name.
    pub name: String,
    /// Which argument the cursor is in, by position.
    pub arg: usize,
    /// The label the argument has (`on: house`), when it has one.
    pub label: Option<String>,
}

/// The call whose `(` is the innermost one open before `offset`.
pub fn call_at(text: &str, offset: u32) -> Option<Call> {
    let b = text.as_bytes();
    let at = (offset as usize).min(b.len());
    // Back to the `(` no `)` before the cursor closes.
    let mut depth = 0i32;
    let mut i = at;
    let mut commas = 0usize;
    let mut arg_start = at;
    let open = loop {
        if i == 0 {
            return None;
        }
        i -= 1;
        match b[i] {
            b')' | b']' | b'}' => depth += 1,
            b'[' | b'{' if depth == 0 => return None,
            b'(' | b'[' | b'{' if depth > 0 => depth -= 1,
            b'(' => break i,
            b',' if depth == 0 => {
                if commas == 0 {
                    arg_start = i + 1;
                }
                commas += 1;
            }
            b'"' => i = text[..i].rfind('"')?,
            _ => {}
        }
    };
    if commas == 0 {
        arg_start = open + 1;
    }
    let name_start = word_start(b, open);
    if name_start == open {
        return None;
    }
    let name = text[name_start..open].to_string();
    let recv = (name_start > 0 && b[name_start - 1] == b'.')
        .then(|| {
            let end = name_start - 1;
            let end = if end > 0 && b[end - 1] == b'?' {
                end - 1
            } else {
                end
            };
            receiver_start(text, end as u32).map(|s| (s, end as u32))
        })
        .flatten();
    // `label: value`: the argument's label.
    let arg = text[arg_start..at].trim_start();
    let label = arg
        .split_once(':')
        .map(|(l, _)| l.trim())
        .filter(|l| !l.is_empty() && l.bytes().all(is_word))
        .map(str::to_string);
    Some(Call {
        recv,
        name,
        arg: commas,
        label,
    })
}

/// A signature: its label, each parameter's name and type and its text in the
/// label, and its doc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sig {
    pub label: String,
    pub params: Vec<(String, Ty, String)>,
    pub doc: Option<String>,
    /// The call's other forms, shown beside it: `world.block_at(p)` and
    /// `world.block_at(p, as: @kind)` [B6; blocks-1].
    pub more: Vec<Sig>,
}

fn sig_of(
    cx: &dyn Names,
    head: String,
    params: Vec<(String, Ty)>,
    tail: String,
    doc: Option<String>,
) -> Sig {
    let texts: Vec<String> = params
        .iter()
        .map(|(n, t)| format!("{n}: {}", t.name(cx)))
        .collect();
    Sig {
        label: format!("{head}({}){tail}", texts.join(", ")),
        params: params
            .into_iter()
            .zip(texts)
            .map(|((n, t), text)| (n, t, text))
            .collect(),
        doc: doc.filter(|d| !d.is_empty()),
        more: Vec::new(),
    }
}

/// A host member's call: its parameters with their defaults (`by: Player? = none`).
fn host_call_sig(a: &Analysis, head: String, m: &HostMember) -> Sig {
    let cx = a.names();
    let mut sig = sig_of(
        &cx,
        head,
        m.params.iter().map(|p| (p.name.clone(), p.ty)).collect(),
        ret_tail(&cx, m.result, m.fails),
        Some(m.doc.clone()),
    );
    let texts: Vec<String> = m
        .params
        .iter()
        .map(|p| nav::host_param(&a.prelude, p, &cx))
        .collect();
    if let Some(open) = sig.label.find('(') {
        let tail = ret_tail(&cx, m.result, m.fails);
        sig.label = format!("{}({}){tail}", &sig.label[..open], texts.join(", "));
    }
    for (p, text) in sig.params.iter_mut().zip(texts) {
        p.2 = text;
    }
    sig
}

fn ret_tail(cx: &dyn Names, ret: Ty, fails: Option<Ty>) -> String {
    let mut s = String::new();
    if ret != Ty::Unit {
        s.push_str(&format!(" -> {}", ret.name(cx)));
    }
    if let Some(e) = fails {
        s.push_str(&format!(" fails {}", e.name(cx)));
    }
    s
}

/// The function `name` called on a value of type `ty`.
pub fn sig_on(a: &Analysis, ty: Ty, name: &str) -> Option<Sig> {
    let cx = a.names();
    let ty = ty.inner().unwrap_or(ty);
    let comp = match ty {
        Ty::Needed(c) | Ty::Remote(c) => a.units.get(c as usize),
        Ty::Struct(s) => a
            .units
            .iter()
            .find(|c| c.name == s.name && c.fns.iter().any(|f| f.name == name)),
        _ => None,
    };
    if let Some(c) = comp
        && let Some(f) = c.fns.iter().find(|f| f.name == name && nav::written(f))
    {
        return Some(fn_sig(a, c, f));
    }
    if ty == Ty::Str
        && let Some(op) = StrOp::of(name).filter(|op| !op.is_property())
    {
        return Some(str_sig(&cx, op));
    }
    if let Ty::Trait(t) | Ty::Thing(t) = ty {
        let t = a.prelude.traits.get(t as usize)?;
        let f = t.fns.iter().find(|f| f.name == name)?;
        return Some(sig_of(
            &cx,
            format!("fn {}.{}", t.name, f.name),
            f.params.clone(),
            ret_tail(&cx, f.ret, f.fails),
            f.doc.clone(),
        ));
    }
    let host = |r: Ty| r == ty || (r.is_carrier() && ty.fits(r));
    let m = a
        .prelude
        .members
        .iter()
        .find(|m| m.name == name && host(m.receiver))?;
    let head = format!("fn {}.{}", m.receiver.name(&cx), m.name);
    let mut sig = host_call_sig(a, head.clone(), m);
    // The forms of the member that code writes under its name (the profile's
    // `written_as`; Manifold's `world.block_at(p, as: @kind)`, the cell read as that
    // type [B6; blocks-1]).
    for form in
        a.prelude.members.iter().filter(|b| {
            b.receiver == m.receiver && a.prelude.surface.written_as(&b.name) == Some(name)
        })
    {
        sig.more.push(host_call_sig(a, head.clone(), form));
    }
    Some(sig)
}

/// A string operation's call (C02): its one argument, `by:` for `split`, a count for
/// `first` and `last`, else the string to look for.
fn str_sig(cx: &dyn Names, op: StrOp) -> Sig {
    let (name, ty) = match op {
        StrOp::Split => ("by", Ty::Str),
        _ if op.takes_count() => ("n", Ty::Int),
        _ => ("x", Ty::Str),
    };
    let text = format!("{name}: {}", ty.name(cx));
    debug_assert!(op.signature().contains(&text), "{}", op.signature());
    Sig {
        label: op.signature().to_string(),
        params: vec![(name.to_string(), ty, text)],
        doc: Some(op.doc().to_string()),
        more: Vec::new(),
    }
}

fn fn_sig(a: &Analysis, c: &UnitSig, f: &patina_sema::FnSig) -> Sig {
    let cx = a.names();
    let tail = ret_tail(&cx, f.ret, f.fails);
    let mut sig = sig_of(
        &cx,
        format!("fn {}.{}", c.name, f.name),
        f.params.iter().map(|p| (p.name.clone(), p.ty)).collect(),
        tail.clone(),
        nav::fn_doc(a, c, f),
    );
    // A parameter with a default is said with it, as a host member's is: a call may
    // leave it out [base-lib-3].
    if f.params.iter().any(|p| p.default.is_some()) {
        for (p, sp) in f.params.iter().zip(sig.params.iter_mut()) {
            sp.2 = nav::fn_param(&a.prelude, p, std::mem::take(&mut sp.2));
        }
        let texts: Vec<&str> = sig.params.iter().map(|p| p.2.as_str()).collect();
        sig.label = format!("fn {}.{}({}){tail}", c.name, f.name, texts.join(", "));
    }
    sig
}

/// The function `name` called on no value, at `offset` of `rel`: the unit's own,
/// the host's, a struct's literal.
pub fn sig_named(a: &Analysis, rel: &str, offset: u32, name: &str) -> Option<Sig> {
    let cx = a.names();
    if let Some(c) = unit_at(a, rel, offset)
        && let Some(f) = c.fns.iter().find(|f| f.name == name && nav::written(f))
    {
        return Some(fn_sig(a, c, f));
    }
    if let Some(m) = a.prelude.globals.iter().find(|m| m.name == name) {
        return Some(host_call_sig(a, format!("fn {}", m.name), m));
    }
    if let Some(s) = a.prelude.structs.iter().rev().find(|s| s.name == name)
        && let Ty::Struct(shape) = s.ty
    {
        return Some(sig_of(
            &cx,
            s.name.clone(),
            shape.fields.clone(),
            String::new(),
            None,
        ));
    }
    None
}

/// Which of a call's forms the cursor's argument is in: the first that has its label,
/// or as many arguments; else the first.
fn form<'s>(sig: &'s Sig, call: &Call) -> (usize, &'s Sig) {
    std::iter::once(sig)
        .chain(&sig.more)
        .enumerate()
        .find(|(_, f)| match &call.label {
            Some(l) => f.params.iter().any(|(n, ..)| n == l),
            None => call.arg < f.params.len(),
        })
        .unwrap_or((0, sig))
}

/// The protocol's `SignatureHelp` for `sig` with the cursor in `call`'s argument.
pub fn signature_json(sig: &Sig, call: &Call) -> Value {
    let (which, active_sig) = form(sig, call);
    let active = call
        .label
        .as_ref()
        .and_then(|l| active_sig.params.iter().position(|(n, ..)| n == l))
        .unwrap_or(call.arg);
    let forms: Vec<Value> = std::iter::once(sig)
        .chain(&sig.more)
        .map(|f| {
            let params: Vec<Value> = f
                .params
                .iter()
                .map(|(.., text)| json!({ "label": text }))
                .collect();
            let mut s = json!({ "label": f.label, "parameters": params });
            if let Some(d) = &f.doc {
                s["documentation"] = json!({ "kind": "markdown", "value": d });
            }
            s
        })
        .collect();
    json!({
        "signatures": forms,
        "activeSignature": which,
        "activeParameter": active.min(active_sig.params.len().saturating_sub(1)),
    })
}

/// The type the argument the cursor is in takes, when the call's signature is known.
pub fn arg_type(sig: &Sig, call: &Call) -> Option<Ty> {
    let (_, sig) = form(sig, call);
    match &call.label {
        Some(l) => sig.params.iter().find(|(n, ..)| n == l).map(|(_, t, _)| *t),
        None => sig.params.get(call.arg).map(|(_, t, _)| *t),
    }
}

#[cfg(test)]
#[path = "../tests/src/complete_test.rs"]
mod tests;
