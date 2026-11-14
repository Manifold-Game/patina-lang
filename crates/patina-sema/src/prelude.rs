//! The host prelude: a host's surface written in Patina (docs/compiler-architecture.md,
//! "Bindings: Patina names to host functions"). A host ships a `.pta` file of `host`
//! items and enums; each `host fn`, `host let` and `host event` gives a Patina
//! signature and names the host target it is, by the host description's own names
//! (`"Player.tell"`). The checker reads only this; the host backend lowers each target.
//!
//! A target is one of: a member or event of the host description (`"Player.tell"`,
//! `"Entity.interacted"`), something the backend makes in the guest (`"guest:…"`), or
//! nothing: a signature this host has no implementation for yet, which checks but
//! fails the run that calls it.

use patina_host::BindingId;
use patina_syntax::ast::{self, HostKind};
use patina_syntax::{TextRange, parse_file};

use crate::diag::Diagnostic;
use crate::ty::{HostTy, Repr, Ty};

/// A `host type`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostTypeSig {
    pub name: String,
    pub repr: Repr,
    /// For an asset type, the host's asset kind (`item`, `sound`).
    pub asset_kind: Option<String>,
}

/// An enum of the prelude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumSig {
    pub name: String,
    pub cases: Vec<String>,
}

/// What predicted code may do with a host binding (P3; the host description's
/// `predicted` column): the backend fills it in from its host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Predicted {
    /// Answered by the press's reaction on the presser's own body (motion, cues,
    /// cooldowns, traces): predicted and undone with it.
    Route,
    /// A read of what the player's machine has.
    Read,
    /// Only the server may: in predicted code it goes in `server { }`.
    #[default]
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    /// `host fn`: called with arguments.
    Fn,
    /// `host let`: read as a field.
    Let,
}

/// A parameter: the first is bare, the rest labelled with their names [C12].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSig {
    pub name: String,
    pub ty: Ty,
    /// What a labelled parameter takes when the call leaves it out.
    pub default: Option<crate::items::Const>,
}

/// A `host fn` or `host let` on a receiver type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostMember {
    pub receiver: Ty,
    pub name: String,
    pub kind: MemberKind,
    pub params: Vec<ParamSig>,
    pub result: Ty,
    /// The host target; `None` when this host has none yet.
    pub target: Option<String>,
    pub id: BindingId,
    pub doc: String,
    /// What predicted code may do with it [P3].
    pub predicted: Predicted,
}

/// A `host event`: what a component's `on` handler hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEventSig {
    pub name: String,
    /// Parameters by position [D21]. An `Entity` parameter may be filtered to
    /// `Player`.
    pub params: Vec<ParamSig>,
    pub target: Option<String>,
    pub id: BindingId,
    pub doc: String,
}

/// A host's surface, read from its prelude.
/// A struct: the prelude's or the mod's [A4].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructSig {
    pub name: String,
    /// Its type (a [`Ty::Struct`]): the fields and their types.
    pub ty: Ty,
    /// Each field's default, when it has one [Q2].
    pub defaults: Vec<Option<crate::items::Const>>,
    /// Each field whose default is written but is a mistake (reported at the
    /// struct): a literal that leaves the field out says nothing more.
    pub broken: Vec<bool>,
    /// Where each field's type is written.
    pub field_ranges: Vec<TextRange>,
    /// The traits it offers, by index in [`HostPrelude::traits`] [X3].
    pub traits: Vec<u16>,
    pub public: bool,
    /// The file it is declared in (empty for the prelude's) and its name's range.
    pub file: String,
    pub name_range: TextRange,
}

impl StructSig {
    pub fn shape(&self) -> &'static crate::ty::StructTy {
        match self.ty {
            Ty::Struct(s) => s,
            _ => unreachable!("a struct's type is a struct"),
        }
    }
}

/// One function a trait promises [X3].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitFn {
    pub name: String,
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    /// What it fails with, when the trait says it may [X3].
    pub fails: Option<Ty>,
    /// It has a default (`=> false`): an offerer may leave it out.
    pub has_default: bool,
}

/// A trait: what the types offering it promise [X3].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitSig {
    pub name: String,
    pub fns: Vec<TraitFn>,
    pub events: Vec<String>,
    pub public: bool,
    pub file: String,
    pub name_range: TextRange,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostPrelude {
    pub types: Vec<HostTypeSig>,
    pub enums: Vec<EnumSig>,
    /// Enums whose cases carry values (each a [`Ty::Payload`]) [A3].
    pub payloads: Vec<Ty>,
    /// Structs, the prelude's then the mod's [A4].
    pub structs: Vec<StructSig>,
    /// Traits, the prelude's then the mod's [X3].
    pub traits: Vec<TraitSig>,
    pub members: Vec<HostMember>,
    pub events: Vec<HostEventSig>,
    /// Values named on their own: `world`, `Side` (their receiver is `Unit`).
    pub globals: Vec<HostMember>,
    /// The asset kinds only the server can resolve (a loot table, a team kind):
    /// predicted code reads a setting of such a kind inside `server { }` only.
    /// The host says which (its `assets_predicted`); empty when it says nothing.
    pub server_assets: std::collections::BTreeSet<String>,
}

impl HostPrelude {
    /// For a type that names an asset only the server can resolve, the asset's
    /// kind (`loot_table`).
    pub fn server_asset(&self, ty: Ty) -> Option<&str> {
        let Ty::Host(h) = ty else { return None };
        if h.repr != Repr::Asset {
            return None;
        }
        let kind = self.types.get(h.id as usize)?.asset_kind.as_deref()?;
        self.server_assets.contains(kind).then_some(kind)
    }

    pub fn event(&self, name: &str) -> Option<&HostEventSig> {
        self.events.iter().find(|e| e.name == name)
    }

    /// The member `name` of `receiver`; a `Player` also has its body's (`Entity`)
    /// members.
    pub fn member(&self, receiver: Ty, name: &str) -> Option<&HostMember> {
        self.members
            .iter()
            .find(|m| m.receiver == receiver && m.name == name)
            .or_else(|| {
                (receiver == Ty::Player)
                    .then(|| {
                        self.members
                            .iter()
                            .find(|m| m.receiver == Ty::Entity && m.name == name)
                    })
                    .flatten()
            })
    }

    pub fn members_of(&self, receiver: Ty) -> impl Iterator<Item = &HostMember> {
        self.members.iter().filter(move |m| {
            m.receiver == receiver || (receiver == Ty::Player && m.receiver == Ty::Entity)
        })
    }

    pub fn binding(&self, id: BindingId) -> Option<&HostMember> {
        self.members
            .iter()
            .chain(&self.globals)
            .find(|m| m.id == id)
    }

    /// A value named on its own: `world`.
    pub fn global(&self, name: &str) -> Option<&HostMember> {
        self.globals.iter().find(|m| m.name == name)
    }

    /// Every binding: members, then globals.
    pub fn all_members(&self) -> impl Iterator<Item = &HostMember> {
        self.members.iter().chain(&self.globals)
    }

    /// Say what predicted code may do with binding `id` [P3].
    pub fn set_predicted(&mut self, id: BindingId, p: Predicted) {
        for m in self.members.iter_mut().chain(self.globals.iter_mut()) {
            if m.id == id {
                m.predicted = p;
            }
        }
    }

    /// A type named in source: a built-in or one of the prelude's.
    pub fn ty(&self, name: &str) -> Option<Ty> {
        if let Some(t) = Ty::builtin(name) {
            return Some(t);
        }
        if let Some(i) = self.types.iter().position(|t| t.name == name) {
            return Some(Ty::Host(HostTy {
                id: i as u16,
                repr: self.types[i].repr,
            }));
        }
        if let Some(e) = self
            .enums
            .iter()
            .position(|e| e.name == name)
            .map(|i| Ty::Enum(i as u16))
        {
            return Some(e);
        }
        if let Some(p) = self
            .payloads
            .iter()
            .find(|p| matches!(p, Ty::Payload(x) if x.name == name))
        {
            return Some(*p);
        }
        if let Some(s) = self.structs.iter().find(|s| s.name == name) {
            return Some(s.ty);
        }
        self.traits
            .iter()
            .position(|t| t.name == name)
            .map(|i| Ty::Trait(i as u16))
    }

    /// The struct named `name`.
    pub fn strukt(&self, name: &str) -> Option<&StructSig> {
        self.structs.iter().find(|s| s.name == name)
    }

    /// The struct of type `ty`.
    pub fn struct_of(&self, ty: Ty) -> Option<&StructSig> {
        let Ty::Struct(s) = ty else { return None };
        self.structs.iter().find(|x| x.name == s.name)
    }

    /// Whether type `ty` offers trait `t` [X3].
    pub fn offers(&self, ty: Ty, t: u16) -> bool {
        self.struct_of(ty).is_some_and(|s| s.traits.contains(&t))
    }

    pub fn trait_name(&self, id: u16) -> String {
        self.traits
            .get(id as usize)
            .map_or_else(|| "?".into(), |t| t.name.clone())
    }

    /// The asset type of asset kind `kind` (`item` to `Item`).
    pub fn asset_type(&self, kind: &str) -> Option<Ty> {
        let i = self
            .types
            .iter()
            .position(|t| t.asset_kind.as_deref() == Some(kind))?;
        Some(Ty::Host(HostTy {
            id: i as u16,
            repr: Repr::Asset,
        }))
    }

    pub fn type_name(&self, id: u16) -> String {
        self.types
            .get(id as usize)
            .map_or_else(|| "?".into(), |t| t.name.clone())
    }

    pub fn enum_name(&self, id: u16) -> String {
        self.enums
            .get(id as usize)
            .map_or_else(|| "?".into(), |e| e.name.clone())
    }
}

/// The `//` comment lines just above `range` in `src`, joined.
fn doc_above(src: &str, range: TextRange) -> String {
    let before = &src[..range.start as usize];
    let mut lines: Vec<&str> = Vec::new();
    for line in before
        .lines()
        .rev()
        .skip(usize::from(!before.ends_with('\n')))
    {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("//") {
            lines.push(c.trim());
        } else {
            break;
        }
    }
    lines.reverse();
    lines.join(" ")
}

/// Read a prelude. Mistakes in it are the host's, reported as diagnostics.
pub fn read(src: &str) -> (HostPrelude, Vec<Diagnostic>) {
    let parse = parse_file(src);
    let mut diags: Vec<Diagnostic> = parse
        .errors
        .iter()
        .map(|e| Diagnostic::error("P0101", e.range, e.message.clone()))
        .collect();
    let mut p = HostPrelude::default();
    let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
        return (p, diags);
    };
    // Types and enums first, so signatures can name them in any order.
    for item in sf.host_items() {
        if item.kind() != Some(HostKind::Type) {
            continue;
        }
        let names = item.names();
        let Some(name) = names.first() else { continue };
        let (repr, asset_kind) = match names.get(1).map(|t| t.text.as_str()) {
            Some("asset") => (Repr::Asset, names.get(2).map(|t| t.text.clone())),
            Some("entity") => (Repr::Entity, None),
            Some("part") => (Repr::EntityName, None),
            Some("unit") => (Repr::Unit, None),
            Some("placed") => (Repr::Placed, None),
            Some("point") => (Repr::Point, None),
            Some("hit") => (Repr::Hit, None),
            other => {
                diags.push(Diagnostic::error(
                    "P0801",
                    item.range(),
                    format!(
                        "a host type is `asset(kind)`, `entity` or `part`, not {}",
                        other.unwrap_or("nothing")
                    ),
                ));
                continue;
            }
        };
        p.types.push(HostTypeSig {
            name: name.text.clone(),
            repr,
            asset_kind,
        });
    }
    // Enums, structs and traits: shared with the mod's files.
    for (_, d) in declare_types(&mut p, &[("", &parse.tree)]) {
        diags.push(d);
    }
    let mut next_id = 1u32;
    for item in sf.host_items() {
        let Some(kind) = item.kind() else { continue };
        if kind == HostKind::Type {
            continue;
        }
        let names = item.names();
        let doc = doc_above(src, item.range());
        let target = item.target();
        let ty_of = |t: Option<ast::TypeRef<'_>>, diags: &mut Vec<Diagnostic>| -> Ty {
            let Some(n) = t.and_then(|t| t.name()) else {
                return Ty::Unit;
            };
            let optional = t.is_some_and(|t| t.optional());
            p.ty(&n.text)
                .map(|ty| if optional { Ty::opt(ty) } else { ty })
                .unwrap_or_else(|| {
                    diags.push(Diagnostic::error(
                        "P0802",
                        n.range,
                        format!("the prelude names no type `{}`", n.text),
                    ));
                    Ty::Error
                })
        };
        let mut params = Vec::new();
        for param in item.params() {
            let Some(pn) = param.name() else { continue };
            let ty = ty_of(param.ty(), &mut diags);
            // A default is an enum case: `as: Style = .chat`, `until: Until = .itself`.
            let default = param.default().and_then(|d| match (d.kind(), ty) {
                (ast::ExprKind::DotCase(Some(c)), Ty::Enum(e)) => p.enums[e as usize]
                    .cases
                    .iter()
                    .position(|x| *x == c.text)
                    .map(|i| crate::items::Const::Enum(e, i as u16)),
                (ast::ExprKind::DotCase(Some(c)), Ty::Payload(pl)) => pl
                    .case(&c.text)
                    .filter(|i| pl.cases[*i].1.is_empty())
                    .map(|i| crate::items::Const::Case(i as u16)),
                _ => None,
            });
            params.push(ParamSig {
                name: pn.text.clone(),
                ty,
                default,
            });
        }
        let id = BindingId(next_id);
        next_id += 1;
        if kind == HostKind::Event {
            if names.is_empty() {
                continue;
            }
            // `entity.motion.ended`: an event named in several words.
            let name: Vec<&str> = names.iter().map(|t| t.text.as_str()).collect();
            p.events.push(HostEventSig {
                name: name.join("."),
                params,
                target,
                id,
                doc,
            });
            continue;
        }
        // A value named on its own: `host let world: World`.
        if !item.has_receiver()
            && kind == HostKind::Let
            && let Some(name) = names.first()
        {
            let result = ty_of(item.ty(), &mut diags);
            p.globals.push(HostMember {
                receiver: Ty::Unit,
                name: name.text.clone(),
                kind: MemberKind::Let,
                params,
                result,
                target,
                id,
                doc,
                predicted: Predicted::Server,
            });
            continue;
        }
        let (receiver, name) = match (item.has_receiver(), names.as_slice()) {
            (true, [r, n, ..]) => (r, n),
            _ => {
                diags.push(Diagnostic::error(
                    "P0803",
                    item.range(),
                    "a host function or field names its receiver: `Player.tell`",
                ));
                continue;
            }
        };
        let Some(receiver_ty) = p.ty(&receiver.text) else {
            diags.push(Diagnostic::error(
                "P0802",
                receiver.range,
                format!("the prelude names no type `{}`", receiver.text),
            ));
            continue;
        };
        let result = ty_of(item.ty(), &mut diags);
        p.members.push(HostMember {
            receiver: receiver_ty,
            name: name.text.clone(),
            kind: if kind == HostKind::Let {
                MemberKind::Let
            } else {
                MemberKind::Fn
            },
            params,
            result,
            target,
            id,
            doc,
            predicted: Predicted::Server,
        });
    }
    (p, diags)
}

/// Declare the enums, structs and traits of `files` (each `(path, tree)`) into
/// `prelude`, after its own: plain enums first, then the enums whose cases carry
/// values and the structs, each once every type it names is known (so they may
/// name each other in any order, but never themselves), then the traits and what
/// each struct offers. Each diagnostic comes with the path of its file.
pub fn declare_types(
    prelude: &mut HostPrelude,
    files: &[(&str, &patina_syntax::SyntaxNode)],
) -> Vec<(String, Diagnostic)> {
    use crate::ty::{PayloadTy, StructTy};
    let mut diags: Vec<(String, Diagnostic)> = Vec::new();
    // A type's name is its own: not one the host already has (until imports exist
    // [X1], a mod's type that took one was never looked at, without a word), and
    // declared once in the mod. A declaration under a name already taken is
    // reported and left out of everything below.
    let mut taken: Vec<(&str, &str, TextRange)> = Vec::new();
    let mut left_out: Vec<(&str, TextRange)> = Vec::new();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        let mut names: Vec<&patina_syntax::SyntaxToken> = sf
            .enums()
            .filter_map(|e| e.name())
            .chain(sf.structs().filter_map(|s| s.name()))
            .chain(sf.traits().filter_map(|t| t.name()))
            .collect();
        names.sort_by_key(|n| n.range.start);
        for n in names {
            if prelude.ty(&n.text).is_some() {
                diags.push((
                    file.to_string(),
                    Diagnostic::error(
                        "P0404",
                        n.range,
                        format!(
                            "`{}` is one of the engine's own types, so a mod's type can't take its name",
                            n.text
                        ),
                    )
                    .help("give it another name: the engine's names are always there"),
                ));
                left_out.push((file, n.range));
            } else if let Some((_, first_file, first)) =
                taken.iter().find(|(t, _, _)| *t == n.text.as_str())
            {
                let d =
                    Diagnostic::error("P0404", n.range, format!("`{}` is declared twice", n.text));
                diags.push((
                    file.to_string(),
                    if first_file == file {
                        d.label(*first, "first declared here")
                    } else {
                        d.help(format!("the first is in {first_file}"))
                    },
                ));
                left_out.push((file, n.range));
            } else {
                taken.push((n.text.as_str(), file, n.range));
            }
        }
    }
    let out = |file: &str, n: &patina_syntax::SyntaxToken| {
        left_out.iter().any(|(f, r)| *f == file && *r == n.range)
    };
    // One name, one case or field: the second is an error and is left out.
    let twice = |n: &patina_syntax::SyntaxToken, owner: &str| {
        Diagnostic::error(
            "P0402",
            n.range,
            format!("`{}` already belongs to `{owner}`", n.text),
        )
    };
    // Plain enums.
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for e in sf.enums() {
            let Some(name) = e.name() else { continue };
            if out(file, name) || e.cases().any(|c| c.params().next().is_some()) {
                continue;
            }
            let mut cases: Vec<String> = Vec::new();
            for c in e.cases().filter_map(|c| c.name()) {
                if cases.contains(&c.text) {
                    diags.push((file.to_string(), twice(c, &name.text)));
                } else {
                    cases.push(c.text.clone());
                }
            }
            prelude.enums.push(EnumSig {
                name: name.text.clone(),
                cases,
            });
        }
    }
    // Trait names, so a parameter can name one before its signature is read.
    let first_trait = prelude.traits.len();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for t in sf.traits() {
            let Some(name) = t.name() else { continue };
            if out(file, name) {
                continue;
            }
            prelude.traits.push(TraitSig {
                name: name.text.clone(),
                fns: Vec::new(),
                events: Vec::new(),
                public: t.is_pub(),
                file: file.to_string(),
                name_range: name.range,
            });
        }
    }
    // Structs and enums with values: each once all the types it names are known.
    #[derive(Clone, Copy)]
    enum Pending<'a> {
        Struct(&'a str, ast::StructItem<'a>),
        Payload(&'a str, ast::EnumItem<'a>),
    }
    let mut pending: Vec<Pending<'_>> = Vec::new();
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for e in sf.enums() {
            if e.name().is_some_and(|n| !out(file, n))
                && e.cases().any(|c| c.params().next().is_some())
            {
                pending.push(Pending::Payload(file, e));
            }
        }
        for s in sf.structs() {
            if s.name().is_some_and(|n| !out(file, n)) {
                pending.push(Pending::Struct(file, s));
            }
        }
    }
    fn resolve(p: &HostPrelude, t: Option<ast::TypeRef<'_>>) -> Option<Ty> {
        let t = t?;
        let n = t.name()?;
        match p.ty(&n.text)? {
            Ty::Trait(_) => None,
            ty if t.optional() => Some(Ty::opt(ty)),
            ty => Some(ty),
        }
    }
    loop {
        let before = pending.len();
        let mut left = Vec::new();
        for item in pending {
            match item {
                Pending::Payload(file, e) => {
                    let mut cases: Vec<(String, Vec<(String, Ty)>)> = Vec::new();
                    let mut ok = true;
                    let mut found = Vec::new();
                    let owner = e.name().map(|n| n.text.clone()).unwrap_or_default();
                    for c in e.cases() {
                        if let Some(n) = c.name()
                            && cases.iter().any(|(have, _)| *have == n.text)
                        {
                            found.push(twice(n, &owner));
                            continue;
                        }
                        let mut fields = Vec::new();
                        for prm in c.params() {
                            let Some(pn) = prm.name() else { continue };
                            match resolve(prelude, prm.ty()) {
                                Some(ty) => fields.push((pn.text.clone(), ty)),
                                None => ok = false,
                            }
                        }
                        if let Some(n) = c.name() {
                            cases.push((n.text.clone(), fields));
                        }
                    }
                    if ok {
                        diags.extend(found.into_iter().map(|d| (file.to_string(), d)));
                    }
                    match (ok, e.name()) {
                        (true, Some(n)) => prelude.payloads.push(Ty::payload(PayloadTy {
                            name: n.text.clone(),
                            cases,
                        })),
                        (true, None) => {}
                        (false, _) => left.push(item),
                    }
                }
                Pending::Struct(file, s) => {
                    let mut fields = Vec::new();
                    let mut defaults = Vec::new();
                    let mut broken = Vec::new();
                    let mut field_ranges = Vec::new();
                    let mut ok = true;
                    // Kept until the struct is declared: it may be read again once
                    // a type it names is known.
                    let mut found = Vec::new();
                    let owner = s.name().map(|n| n.text.clone()).unwrap_or_default();
                    for f in s.fields() {
                        let Some(fname) = f.name() else { continue };
                        if fields
                            .iter()
                            .any(|(have, _): &(String, Ty)| *have == fname.text)
                        {
                            found.push(twice(fname, &owner));
                            continue;
                        }
                        match resolve(prelude, f.ty()) {
                            Some(ty) => {
                                let default = f.default().and_then(|d| {
                                    field_default(d, &fname.text, ty, prelude, &mut found)
                                });
                                broken.push(f.default().is_some() && default.is_none());
                                defaults.push(default);
                                field_ranges.push(f.ty().map_or(fname.range, |t| t.range()));
                                fields.push((fname.text.clone(), ty));
                            }
                            None => ok = false,
                        }
                    }
                    if ok && s.name().is_some() {
                        diags.extend(found.into_iter().map(|d| (file.to_string(), d)));
                    }
                    match (ok, s.name()) {
                        (true, Some(n)) => {
                            let ty = Ty::strukt(StructTy {
                                name: n.text.clone(),
                                fields,
                            });
                            prelude.structs.push(StructSig {
                                name: n.text.clone(),
                                ty,
                                defaults,
                                broken,
                                field_ranges,
                                traits: Vec::new(),
                                public: s.is_pub(),
                                file: file.to_string(),
                                name_range: n.range,
                            });
                        }
                        (true, None) => {}
                        (false, _) => left.push(item),
                    }
                }
            }
        }
        pending = left;
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }
    // What is left names a type that doesn't exist, a trait, or itself.
    for item in &pending {
        let (file, owner, types): (&str, String, Vec<Option<ast::TypeRef<'_>>>) = match *item {
            Pending::Struct(file, s) => (
                file,
                s.name().map(|n| n.text.clone()).unwrap_or_default(),
                s.fields().map(|f| f.ty()).collect(),
            ),
            Pending::Payload(file, e) => (
                file,
                e.name().map(|n| n.text.clone()).unwrap_or_default(),
                e.cases()
                    .flat_map(|c| c.params().map(|p| p.ty()).collect::<Vec<_>>())
                    .collect(),
            ),
        };
        for t in types {
            let Some(n) = t.and_then(|t| t.name()) else {
                continue;
            };
            let msg = match prelude.ty(&n.text) {
                Some(Ty::Trait(_)) => format!(
                    "a field can't be a trait in this compiler yet: name a struct that offers `{}`",
                    n.text
                ),
                Some(_) if n.text != owner => continue,
                _ if n.text == owner => format!("`{owner}` can't hold itself"),
                _ => format!("there is no type `{}`", n.text),
            };
            diags.push((file.to_string(), Diagnostic::error("P0201", n.range, msg)));
            break;
        }
    }
    // Trait signatures.
    let mut k = first_trait;
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for t in sf.traits() {
            if t.name().is_none_or(|n| out(file, n)) {
                continue;
            }
            let mut fns = Vec::new();
            for f in t.fns() {
                let Some(name) = f.name() else { continue };
                let params = f
                    .params()
                    .filter_map(|prm| {
                        let pn = prm.name()?;
                        Some((
                            pn.text.clone(),
                            resolve(prelude, prm.ty()).unwrap_or(Ty::Error),
                        ))
                    })
                    .collect();
                let ret = match f.ret() {
                    None => Ty::Unit,
                    Some(r) => resolve(prelude, Some(r)).unwrap_or(Ty::Error),
                };
                fns.push(TraitFn {
                    name: name.text.clone(),
                    params,
                    ret,
                    fails: f.fails().and_then(|t| resolve(prelude, Some(t))),
                    has_default: f.body().is_some() || f.arrow_value().is_some(),
                });
            }
            let events = t
                .events()
                .filter_map(|e| e.name().map(|n| n.text.clone()))
                .collect();
            if let Some(sig) = prelude.traits.get_mut(k) {
                sig.fns = fns;
                sig.events = events;
            }
            k += 1;
        }
    }
    // What each struct offers.
    for (file, tree) in files {
        let Some(sf) = ast::SourceFile::cast(tree) else {
            continue;
        };
        for s in sf.structs() {
            let Some(name) = s.name() else { continue };
            if out(file, name) {
                continue;
            }
            let mut offered = Vec::new();
            for t in s.traits() {
                match prelude.traits.iter().position(|x| x.name == t.text) {
                    Some(i) => offered.push(i as u16),
                    None => diags.push((
                        file.to_string(),
                        Diagnostic::error(
                            "P0421",
                            t.range,
                            format!("there is no trait `{}`", t.text),
                        ),
                    )),
                }
            }
            if let Some(sig) = prelude.structs.iter_mut().find(|x| x.name == name.text) {
                sig.traits = offered;
            }
        }
    }
    diags
}

/// A field's default: a value written out, as a var's starting value is (see
/// [`crate::items::written`]), and of the field's type. A mistake in it is reported
/// here, where it is written, so a struct built without the field never holds a
/// value of another type.
fn field_default(
    e: ast::Expr<'_>,
    field: &str,
    ty: Ty,
    p: &HostPrelude,
    diags: &mut Vec<Diagnostic>,
) -> Option<crate::items::Const> {
    use crate::items::{Written, a_type, fit, written};
    match written(e, Some(ty), p, diags) {
        Written::Value(c, vty, range) => match fit(c, vty, ty) {
            Some((c, _)) => Some(c),
            None => {
                diags.push(Diagnostic::error(
                    "P0301",
                    range,
                    format!(
                        "`{field}` is {}, but its default is {}",
                        a_type(p, ty),
                        a_type(p, vty)
                    ),
                ));
                None
            }
        },
        Written::Reported => None,
        Written::BareCase(case, range) => {
            diags.push(
                Diagnostic::error(
                    "P0209",
                    range,
                    format!("`.{case}` doesn't say which enum it comes from."),
                )
                .help("write the enum's name before it: `Phase.waiting`"),
            );
            None
        }
        Written::Not => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    "a field's default must be a value written out in this compiler",
                )
                .help("write the value itself: a number with its unit, `none` or an enum case"),
            );
            None
        }
    }
}
