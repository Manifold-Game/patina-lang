//! What is under the cursor: the hover and go to definition.
//!
//! Both read a front-end check's [`Analysis`]: the typed bodies first (the smallest
//! expression around the cursor, or a local's declaration), then the tree (a
//! declaration's name, a type named in a signature, a range).
//!
//! - **Hover** gives the type of what is under the cursor; for a name, its
//!   declaration (`sync var clicks: int`, a function's signature) with its doc: the
//!   `///` lines above it, as the checker reads them (spec C-L2), a setting's
//!   end-of-line comment (E6), a host member's prelude lines. A setting shows a
//!   range as its type (`let density: 0.0..0.2 = 0.02`) and says the control it
//!   gives: a brush's is an option in the editor's Tool Options, with its unit
//!   (E6; rung 16). A brush and a gizmo say what they are and where they run (E1).
//!   A type from a dependency says its mod and version (X1). A range (`..`, `until`, `down_to`,
//!   with or without a `step`) says which way it counts and whether its end is
//!   included (T4). A function's last parameter that takes any number of values
//!   shows as declared (`values: ..int`, C12).
//! - **Definition** goes to the declaration: within the mod, a local, a member, a
//!   function (a trait's default in the trait's file), an event, an enum case (one
//!   nested in an arm's pattern is its case value's type's), a struct and its
//!   fields, a trait, a component; outside it, a [`Place`] the server finds: the
//!   host's prelude (a member, an event, a type, an enum's case) or a dependency's
//!   declaration (its own files when its folder is known, else its surface).

use patina_backend::BodyRef;
use patina_db::Analysis;
use patina_sema::items::Holder;
use patina_sema::surface::{KindClass, ModifierClass, SurfaceProfile};
use patina_sema::thir::{ExprKind, Node, QueryOf, Stmt, TypedBody};
use patina_sema::{FnSig, Names, Ty, UnitSig};
use patina_syntax::ast::{self, SourceFile};
use patina_syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken, TextRange};
use serde_json::{Value, json};

use crate::text::{Encoding, Lines};

/// A hover's text and the range it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    pub range: TextRange,
    pub markdown: String,
}

impl Hover {
    pub fn json(&self, lines: &Lines<'_>, enc: Encoding) -> Value {
        json!({
            "contents": { "kind": "markdown", "value": self.markdown },
            "range": lines.range_json(self.range, enc),
        })
    }
}

/// What the cursor is on.
enum Target<'a> {
    Expr(&'a patina_sema::thir::Expr, &'a TypedBody),
    Local(&'a TypedBody, usize),
    Emit(&'a TypedBody, usize, TextRange),
    /// A name in the tree: a declaration's, or a type's in a signature.
    Name(&'a SyntaxToken),
    /// A case named in a `match` arm's pattern (`.countdown =>`), of the type the
    /// match is on.
    Case(Ty, &'a SyntaxToken),
}

/// Whether `r` holds the cursor at `offset`: inside it, or just after its end (the
/// cursor after the last letter of a name is still on it).
pub(crate) fn holds(r: TextRange, offset: u32) -> bool {
    r.start <= offset && offset <= r.end
}

/// The innermost expression, local or statement of `rel`'s bodies at `offset`.
fn target<'a>(a: &'a Analysis, rel: &str, offset: u32) -> Option<Target<'a>> {
    let text = a.text(rel)?;
    let mut best: Option<(u32, Target<'a>)> = None;
    // The innermost `match` around the cursor, with the type it is on: an arm's
    // pattern names its cases. A pattern the compiler tests by parts (a literal, a
    // case nested in a case's values) is itself a typed test, so the smallest
    // expression there need not be the `match`.
    let mut matched: Option<(u32, Ty)> = None;
    let consider = |len: u32, t: Target<'a>, best: &mut Option<(u32, Target<'a>)>| {
        if best.as_ref().is_none_or(|(l, _)| len < *l) {
            *best = Some((len, t));
        }
    };
    for (_, which, body, file) in &a.bodies {
        // A getter, a held call or a world check is made by the compiler: no code of
        // its own (a check's code is its timer's, found there).
        if file != rel || matches!(which, BodyRef::Getter(_) | BodyRef::Check(_)) {
            continue;
        }
        let whole = body.range.cover(body.header);
        if !holds(whole, offset) {
            continue;
        }
        for (i, l) in body.locals.iter().enumerate() {
            if !l.range.is_empty() && holds(l.range, offset) {
                consider(l.range.len(), Target::Local(body, i), &mut best);
            }
        }
        // Every node is visited: a body is small, and an expression the compiler
        // made (an empty range) may hold the writer's code inside it.
        patina_sema::thir::walk(&body.stmts, &mut |n| match n {
            Node::Expr(e) => {
                // The entity a bare call is made on (`play_sound(…)`) has the call's
                // name for its range, and is not what the name says.
                let implicit = matches!(e.kind, ExprKind::SelfEntity)
                    && text.get(e.range.start as usize..e.range.end as usize) != Some("entity");
                if !e.range.is_empty() && holds(e.range, offset) && !implicit {
                    consider(e.range.len(), Target::Expr(e, body), &mut best);
                    if let ExprKind::Match { scrutinee, .. } = &e.kind
                        && matched.is_none_or(|(l, _)| e.range.len() < l)
                    {
                        matched = Some((e.range.len(), crate::complete::arms_type(a, scrutinee)));
                    }
                }
                true
            }
            Node::Stmt(s) => {
                if let Stmt::Emit { event, range, .. } = s
                    && holds(*range, offset)
                {
                    consider(range.len(), Target::Emit(body, *event, *range), &mut best);
                }
                true
            }
        });
    }
    // A declaration's name is the tree's (a local's is its body's: it has a type),
    // and so is a name no body covers (a type in a signature).
    let tree = &a.files.iter().find(|(p, ..)| p == rel)?.2.tree;
    let tok = name_at(tree, offset);
    if let Some(tok) = tok
        && is_decl(a, rel, tok)
        && !matches!(&best, Some((_, Target::Local(b, i))) if b.locals[*i].range == tok.range)
    {
        return Some(Target::Name(tok));
    }
    // A case in an arm's pattern is the matched value's type's; one nested in a case's
    // values is that value's type's. A type in a pattern (`Entity with Effects`) is a
    // name like any other.
    if let (Some(tok), Some((_, scrutinee))) = (tok, matched) {
        let path = path_to(tree, tok.range.start);
        let in_arm: Vec<&SyntaxNode> = path
            .iter()
            .rev()
            .take_while(|n| n.kind != SyntaxKind::MatchExpr)
            .copied()
            .collect();
        if in_arm.iter().any(|n| n.kind == SyntaxKind::Pattern) {
            if in_arm.iter().any(|n| n.kind == SyntaxKind::TypeRef) {
                return Some(Target::Name(tok));
            }
            if let Some(ty) = case_owner(a, &path, scrutinee, tok) {
                return Some(Target::Case(ty, tok));
            }
            // A name the arm gives a value is a local; a value's label says nothing.
            return match best {
                Some((_, t @ Target::Local(..))) => Some(t),
                _ => None,
            };
        }
    }
    if best.is_none()
        && let Some(tok) = tok
        && let Some(ty) = named_case(a, tree, tok)
    {
        return Some(Target::Case(ty, tok));
    }
    best.map(|(_, t)| t).or(tok.map(Target::Name))
}

/// `Axis.yaw` outside a body (a setting's value, which no typed body holds): the
/// enum `tok` is a case of, when the name before the dot is an enum's.
fn named_case(a: &Analysis, tree: &SyntaxNode, tok: &SyntaxToken) -> Option<Ty> {
    let path = path_to(tree, tok.range.start);
    let field = path
        .iter()
        .rev()
        .find(|n| n.kind == SyntaxKind::FieldExpr)?;
    // The name after the dot is this token; before it, the enum's name alone.
    let after = field
        .descendant_tokens()
        .into_iter()
        .rev()
        .find(|t| t.kind == SyntaxKind::Ident)?;
    if after.range != tok.range {
        return None;
    }
    let base = field.nodes().next()?;
    let ty = a.prelude.ty(base.text().trim())?;
    let (_, cases) = cases_of(a, ty)?;
    cases.iter().any(|(c, _)| *c == tok.text).then_some(ty)
}

/// The type whose case `tok` names, in an arm's pattern over a value of type `ty`:
/// `ty` for the case at the top, a case value's type for one nested in it (in
/// `.shot(.fast, _)`, `fast` is a case of the type of `shot`'s first value). None when
/// `tok` names no case (a value's label, a name the arm gives a value).
fn case_owner(a: &Analysis, path: &[&SyntaxNode], mut ty: Ty, tok: &SyntaxToken) -> Option<Ty> {
    let arm = path.iter().rposition(|n| n.kind == SyntaxKind::MatchArm)?;
    let mut below = path[arm + 1..].iter().copied();
    let mut pattern = below.next().filter(|n| n.kind == SyntaxKind::Pattern)?;
    loop {
        let case = match ast::Pattern::cast(pattern)?.kind() {
            ast::PatternKind::Case(case) => case,
            _ => return None,
        };
        // The cursor is in one of the case's values, or on the case itself.
        let Some(value) = below.next().filter(|n| n.kind == SyntaxKind::CaseValue) else {
            return (case.range == tok.range).then_some(ty);
        };
        let (_, cases) = cases_of(a, ty)?;
        let (_, values) = cases.into_iter().find(|(c, _)| *c == case.text)?;
        // A labelled value is the one of that name; the others go by position.
        let label = value
            .node(SyntaxKind::Label)
            .and_then(|l| l.token_kind(SyntaxKind::Ident));
        ty = match label {
            Some(l) => values.iter().find(|(n, _)| *n == l.text)?.1,
            None => {
                let at = pattern
                    .nodes()
                    .filter(|n| n.kind == SyntaxKind::CaseValue)
                    .position(|n| n.range == value.range)?;
                values.get(at)?.1
            }
        };
        pattern = below.next().filter(|n| n.kind == SyntaxKind::Pattern)?;
    }
}

/// An enum's cases: each one's name and the values it carries, by name and type.
pub(crate) type Cases = Vec<(String, Vec<(String, Ty)>)>;

/// The enum a matched value's type is: its name and its cases.
pub(crate) fn cases_of(a: &Analysis, ty: Ty) -> Option<(String, Cases)> {
    let ty = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    match ty {
        Ty::Enum(e) => {
            let e = a.prelude.enums.get(e as usize)?;
            Some((
                e.name.clone(),
                e.cases.iter().map(|c| (c.clone(), Vec::new())).collect(),
            ))
        }
        Ty::Payload(p) => Some((p.name.clone(), p.cases.clone())),
        _ => None,
    }
}

/// The identifier at `offset`, or just before it.
fn name_at(tree: &SyntaxNode, offset: u32) -> Option<&SyntaxToken> {
    let mut found = None;
    each_token(tree, &mut |t| {
        if t.kind == SyntaxKind::Ident && holds(t.range, offset) {
            found = Some(t);
        }
    });
    found
}

fn each_token<'t>(n: &'t SyntaxNode, f: &mut dyn FnMut(&'t SyntaxToken)) {
    for c in &n.children {
        match c {
            SyntaxElement::Node(n) => each_token(n, f),
            SyntaxElement::Token(t) => f(t),
        }
    }
}

/// The chain of nodes from the root down to the innermost one holding `offset`.
pub(crate) fn path_to(tree: &SyntaxNode, offset: u32) -> Vec<&SyntaxNode> {
    let mut path = vec![tree];
    let mut at = tree;
    loop {
        let nodes = || {
            at.children.iter().filter_map(|c| match c {
                SyntaxElement::Node(n) => Some(n),
                SyntaxElement::Token(_) => None,
            })
        };
        // The node the offset is inside; else one it ends at (the cursor just after
        // a name).
        let next = nodes()
            .find(|n| n.range.start <= offset && offset < n.range.end)
            .or_else(|| nodes().find(|n| holds(n.range, offset)));
        match next {
            Some(n) => {
                path.push(n);
                at = n;
            }
            None => return path,
        }
    }
}

/// Whether `tok` is the name a declaration of `rel` gives (`fn tok`, `var tok`,
/// `component tok`, an enum's case, a struct's field), not a use of one: its range is
/// the name's range of something the check declared in this file.
fn is_decl(a: &Analysis, rel: &str, tok: &SyntaxToken) -> bool {
    let r = tok.range;
    let members = a
        .components
        .iter()
        .filter(|c| c.file == rel && c.foreign.is_none())
        .any(|c| {
            c.name_range == r
                || c.vars.iter().any(|v| v.name_range == r)
                || c.settings.iter().any(|s| s.name_range == r)
                || c.fns.iter().any(|f| written(f) && f.name_range == r)
                || c.events.iter().any(|e| e.name_range == r)
                || c.needs.iter().any(|n| n.name_range == r)
        });
    let types = a
        .prelude
        .structs
        .iter()
        .any(|s| s.file == rel && s.name_range == r)
        || a.prelude
            .traits
            .iter()
            .any(|t| t.file == rel && t.name_range == r);
    if members || types {
        return true;
    }
    // What only the tree names: enums and their cases, amounts, data kinds, struct
    // fields and trait functions.
    let Some(sf) = a
        .files
        .iter()
        .find(|(p, ..)| p == rel)
        .and_then(|(_, _, parse)| SourceFile::cast(&parse.tree))
    else {
        return false;
    };
    let named = |t: Option<&SyntaxToken>| t.is_some_and(|t| t.range == r);
    sf.enums()
        .any(|e| named(e.name()) || e.cases().any(|c| named(c.name())))
        || sf.kind_items().any(|x| named(x.name()))
        || sf.type_aliases().any(|x| named(x.name()))
        || sf.structs().any(|x| x.fields().any(|f| named(f.name())))
        || sf.traits().any(|t| t.fns().any(|f| named(f.name())))
}

/// What the cursor is on, as a hover says it.
pub fn hover(
    a: &Analysis,
    rel: &str,
    text: &str,
    offset: u32,
    version_of: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<Hover> {
    let tree = &a.files.iter().find(|(p, ..)| p == rel)?.2.tree;
    let cx = a.names();
    let mut out = Hover {
        range: TextRange::empty(offset),
        markdown: String::new(),
    };
    match target(a, rel, offset) {
        Some(Target::Local(body, i)) => {
            let l = &body.locals[i];
            out.range = l.range;
            let word = if body.params.iter().any(|p| p.0 as usize == i) {
                "param"
            } else if l.mutable {
                "var"
            } else {
                "let"
            };
            out.markdown = code(&format!("{word} {}: {}", l.name, l.ty.name(&cx)));
            origin(a, l.ty, version_of, &mut out.markdown);
        }
        Some(Target::Emit(body, event, range)) => {
            let c = &a.components[body.component_index as usize];
            let e = c.events.get(event)?;
            out.range = range;
            out.markdown = code(&event_sig(e, &cx));
        }
        Some(Target::Expr(e, body)) => {
            out.range = e.range;
            let comp = &a.components[body.component_index as usize];
            let (sig, doc) = expr_sig(a, e, comp, body);
            out.markdown = code(&sig.unwrap_or_else(|| e.ty.name(&cx)));
            if let Some(doc) = doc.filter(|d| !d.is_empty()) {
                out.markdown.push_str("\n\n");
                out.markdown.push_str(&doc);
            }
            origin(a, e.ty, version_of, &mut out.markdown);
            // A dependency's function its mod marks `deprecated("…")` [X6].
            if let ExprKind::RemoteCall { qualified, .. } = &e.kind {
                let key = qualified.rsplit("::").next().unwrap_or(qualified);
                deprecated_note(a, key, &mut out.markdown);
            }
        }
        Some(Target::Name(tok)) => {
            out.range = tok.range;
            let (sig, doc) = name_sig(a, rel, tok)?;
            out.markdown = code(&sig);
            if let Some(doc) = doc.filter(|d| !d.is_empty()) {
                out.markdown.push_str("\n\n");
                out.markdown.push_str(&doc);
            }
            // A dependency's type by its name, or its component, unless the mod's own
            // of the name wins [X1].
            let module = a.prelude.origins.get(&tok.text).cloned().or_else(|| {
                let named = || a.components.iter().filter(|c| c.name == tok.text);
                if named().any(|c| c.foreign.is_none()) {
                    return None;
                }
                named().find_map(|c| c.foreign.clone())
            });
            if let Some(m) = module {
                from_mod(&m, version_of, &mut out.markdown);
            }
            deprecated_note(a, &tok.text, &mut out.markdown);
        }
        Some(Target::Case(ty, tok)) => {
            out.range = tok.range;
            let (name, cases) = cases_of(a, ty)?;
            let (case, values) = cases.into_iter().find(|(c, _)| *c == tok.text)?;
            let values: Vec<String> = values
                .iter()
                .map(|(n, t)| format!("{n}: {}", t.name(&cx)))
                .collect();
            out.markdown = code(&if values.is_empty() {
                format!("{name}.{case}")
            } else {
                format!("{name}.{case}({})", values.join(", "))
            });
        }
        None => {}
    }
    // A range says which way it counts and whether its end is included [T4].
    if let Some((range, said)) = range_note(tree, text, offset) {
        if out.markdown.is_empty() {
            out.range = range;
        }
        if !out.markdown.is_empty() {
            out.markdown.push_str("\n\n");
        }
        out.markdown.push_str(&said);
    }
    (!out.markdown.is_empty()).then_some(out)
}

pub(crate) fn code(s: &str) -> String {
    format!("```patina\n{s}\n```")
}

/// "From `beltworks` 0.3.0", for a type a dependency declares [X1].
fn origin(
    a: &Analysis,
    ty: Ty,
    version_of: &mut dyn FnMut(&str) -> Option<String>,
    md: &mut String,
) {
    let inner = match ty {
        Ty::Opt(t) | Ty::List(t) => *t,
        t => t,
    };
    let module = match inner {
        Ty::Component(c) | Ty::Remote(c) => {
            a.components.get(c as usize).and_then(|c| c.foreign.clone())
        }
        _ => {
            let name = inner.name(&a.names());
            a.prelude.origins.get(&name).cloned()
        }
    };
    if let Some(m) = module {
        from_mod(&m, version_of, md);
    }
}

/// "Deprecated: …", for what a dependency marks `deprecated("…")`: a type or
/// component by its name, a member as `Component.member` [X6; crossmod-1 I].
fn deprecated_note(a: &Analysis, key: &str, md: &mut String) {
    if let Some(why) = a.prelude.deprecated.get(key) {
        md.push_str("\n\n**Deprecated**");
        if !why.is_empty() {
            md.push_str(": ");
            md.push_str(why);
        }
    }
}

fn from_mod(module: &str, version_of: &mut dyn FnMut(&str) -> Option<String>, md: &mut String) {
    md.push_str("\n\nFrom `");
    md.push_str(module);
    md.push('`');
    if let Some(v) = version_of(module) {
        md.push(' ');
        md.push_str(&v);
    }
}

/// The signature and doc of what an expression names, when it names something.
fn expr_sig(
    a: &Analysis,
    e: &patina_sema::thir::Expr,
    comp: &UnitSig,
    body: &TypedBody,
) -> (Option<String>, Option<String>) {
    let cx = a.names();
    if let Some(said) = list_or_map_sig(e, comp, body, &cx) {
        return said;
    }
    match &e.kind {
        ExprKind::Var(i) => match comp.vars.get(*i) {
            Some(v) => (
                Some(var_sig(v, &cx, &a.prelude.surface)),
                member_doc(a, &comp.file, v.name_range),
            ),
            None => (None, None),
        },
        ExprKind::NeedVar { component, var } => {
            let c = &a.components[*component as usize];
            match c.vars.get(*var) {
                Some(v) => (
                    Some(format!(
                        "{}.{}",
                        c.name,
                        var_sig(v, &cx, &a.prelude.surface)
                    )),
                    member_doc(a, &c.file, v.name_range),
                ),
                None => (None, None),
            }
        }
        ExprKind::NeedSetting { component, setting } => {
            let c = &a.components[*component as usize];
            match c.settings.get(*setting) {
                Some(s) => (
                    Some(format!("{}.{}", c.name, setting_sig(s, &cx))),
                    setting_doc(c, s),
                ),
                None => (None, None),
            }
        }
        ExprKind::AmountVar { var, .. }
        | ExprKind::MapKey { var, .. }
        | ExprKind::MapAll { var, .. } => match comp.vars.get(*var) {
            Some(v) if e.ty == v.ty => (
                Some(var_sig(v, &cx, &a.prelude.surface)),
                member_doc(a, &comp.file, v.name_range),
            ),
            _ => (None, None),
        },
        ExprKind::Setting(i) => match comp.settings.get(*i) {
            Some(s) => (Some(setting_sig(s, &cx)), setting_doc(comp, s)),
            None => (None, None),
        },
        ExprKind::Need(i) => match comp.needs.get(*i as usize) {
            Some(n) => (Some(format!("needs {}: {}", n.name, n.component)), None),
            None => (None, None),
        },
        ExprKind::Call {
            component, func, ..
        }
        | ExprKind::Start {
            component, func, ..
        }
        | ExprKind::RemoteCall {
            component, func, ..
        } => {
            let c = &a.components[*component as usize];
            match c.fns.get(*func) {
                Some(f) => (Some(fn_sig(&a.prelude, c, f, &cx)), fn_doc(a, c, f)),
                None => (None, None),
            }
        }
        ExprKind::HostCall { binding, .. } => {
            let m = a
                .prelude
                .members
                .iter()
                .chain(&a.prelude.globals)
                .find(|m| m.id == *binding);
            match m {
                // `world.block_at(p, as: @kind)` is written as `block_at`, its answer
                // typed by the kind [B6; blocks-1].
                Some(m) if m.name == BLOCK_AS => {
                    let mut written = m.clone();
                    written.name = "block_at".into();
                    written.result = e.ty;
                    (Some(host_sig(&written, &cx)), Some(m.doc.clone()))
                }
                Some(m) if m.name == OPEN_BLOCK_SCREEN => {
                    let mut written = m.clone();
                    written.name = "open_screen".into();
                    (Some(host_sig(&written, &cx)), Some(m.doc.clone()))
                }
                Some(m) => (Some(host_sig(m, &cx)), Some(m.doc.clone())),
                None => (None, None),
            }
        }
        // `soil.moisture`: a property of a block read as a type [B6; blocks-1].
        ExprKind::BlockOf { key, name, .. } => block_of_sig(a, key, name, e.ty),
        // `block.stage`: the run's own block's property, and what its definition
        // gives each value: light, looks, loot [B2; blocks E6].
        ExprKind::BlockProp(i) => match comp.block().and_then(|b| b.def.as_ref()) {
            Some(def) => block_prop_sig(def, *i as usize, e.ty, &cx),
            None => (None, None),
        },
        ExprKind::TraitCall {
            trait_id, method, ..
        } => {
            let t = a.prelude.traits.get(*trait_id as usize);
            match t.and_then(|t| t.fns.get(*method).map(|f| (t, f))) {
                Some((t, f)) => {
                    let params: Vec<String> = f
                        .params
                        .iter()
                        .map(|(n, ty)| format!("{n}: {}", ty.name(&cx)))
                        .collect();
                    let mut s = format!("fn {}.{}({})", t.name, f.name, params.join(", "));
                    if f.ret != Ty::Unit {
                        s.push_str(&format!(" -> {}", f.ret.name(&cx)));
                    }
                    (Some(s), f.doc.clone())
                }
                None => (None, None),
            }
        }
        ExprKind::EnumCase(en, case) => {
            let name = e.ty.name(&cx);
            let case = match e.ty {
                Ty::Enum(_) => a
                    .prelude
                    .enums
                    .get(*en as usize)
                    .and_then(|x| x.cases.get(*case as usize).cloned()),
                _ => None,
            };
            (case.map(|c| format!("{name}.{c}")), None)
        }
        ExprKind::Field { base, index } => match base.ty {
            Ty::Struct(s) => match s.fields.get(*index) {
                Some((n, t)) => (Some(format!("{}.{n}: {}", s.name, t.name(&cx))), None),
                None => (None, None),
            },
            _ => (None, None),
        },
        // A string's operations [C02]: what each takes and gives, and its words.
        ExprKind::StrOp { op, .. } => (Some(op.signature().to_string()), Some(op.doc().into())),
        _ => (None, None),
    }
}

/// One thing a list or a map is asked, or a `var` one changed by: its name, its
/// signature and what it does, as completion lists it and hover shows it
/// (`docs/limits.md`, Lists and Maps) [T3, A5; lang-core-2].
pub(crate) struct Op {
    pub name: &'static str,
    pub property: bool,
    pub sig: String,
    pub doc: &'static str,
}

/// What a list of type `list` (items `item`) is asked, and how a `var` list
/// changes [T3; lang-core-2].
pub(crate) fn list_ops(list: &str, item: &str) -> Vec<Op> {
    let let_ = |name, ty: String, doc| Op {
        name,
        property: true,
        sig: format!("let {list}.{name}: {ty}"),
        doc,
    };
    let fn_ = |name, params: String, ret: String, doc| Op {
        name,
        property: false,
        sig: if ret.is_empty() {
            format!("fn {list}.{name}({params})")
        } else {
            format!("fn {list}.{name}({params}) -> {ret}")
        },
        doc,
    };
    vec![
        let_(
            "count",
            "int".into(),
            "How many items it holds. `count(x => …)` counts the items the closure says yes for.",
        ),
        let_(
            "first",
            format!("{item}?"),
            "The first item, or `none` when it is empty.",
        ),
        let_(
            "last",
            format!("{item}?"),
            "The last item, or `none` when it is empty.",
        ),
        fn_(
            "max_by",
            format!("key: ({item}) -> number"),
            format!("{item}?"),
            "The item whose key is greatest: the earlier of two alike, `none` of an empty list.",
        ),
        fn_(
            "min_by",
            format!("key: ({item}) -> number"),
            format!("{item}?"),
            "The item whose key is least: the earlier of two alike, `none` of an empty list.",
        ),
        fn_(
            "any",
            format!("test: ({item}) -> bool"),
            "bool".into(),
            "Whether the closure says yes for any item.",
        ),
        fn_(
            "filter",
            format!("test: ({item}) -> bool"),
            list.into(),
            "The items the closure says yes for, in their order.",
        ),
        fn_(
            "contains",
            format!("x: {item}"),
            "bool".into(),
            "Whether an item is `==` to `x`.",
        ),
        fn_(
            "sort_by",
            format!("key: ({item}) -> K"),
            list.into(),
            "The items in the order of the closure's key (a number, a quantity, a moment, or a string by its bytes), least first. Items with equal keys keep their order; a float that is not a number goes last.",
        ),
        fn_(
            "map",
            format!("f: ({item}) -> U"),
            "[U]".into(),
            "What the closure gives for each item, in their order: a new list.",
        ),
        fn_(
            "add",
            format!("x: {item}"),
            String::new(),
            "Puts `x` after the last item of a `var` list.",
        ),
        fn_(
            "insert",
            format!("x: {item}, at: int"),
            String::new(),
            "Puts `x` before item `at` of a `var` list (`at` from 0 to the count). A place outside fails the run at the line.",
        ),
        fn_(
            "remove",
            "at: int".into(),
            format!("{item}?"),
            "Takes item `at` out of a `var` list and gives it, or `none` when the list has no item there.",
        ),
    ]
}

/// What `destroy()` says on hover and in completion: a unique struct's value spent on
/// purpose [A6; lang-core-4].
/// `x.names` on a trait value that structs offer [Q7; versioning-1].
pub(crate) const TRAIT_NAMES_DOC: &str = "Its struct's names: today's first, then the ones it had before (a struct's `was`), newest first. Code that kept a struct's name as a `string` finds it here after a rename.";
pub(crate) const DESTROY_DOC: &str = "Spends this unique value on purpose: it is gone after the call. One that holds coins or an item stack can't be destroyed (P0727): burn its coins with a reason, or hand its stack on, first.";

/// What a map of type `map` (keys `key`, values `value`) is asked [A5; lang-core-2].
pub(crate) fn map_ops(map: &str, key: &str, value: &str) -> Vec<Op> {
    let let_ = |name, ty: String, doc| Op {
        name,
        property: true,
        sig: format!("let {map}.{name}: {ty}"),
        doc,
    };
    let fn_ = |name, params: String, ret: String, doc| Op {
        name,
        property: false,
        sig: format!("fn {map}.{name}({params}) -> {ret}"),
        doc,
    };
    vec![
        let_("count", "int".into(), "How many entries it holds."),
        let_(
            "keys",
            format!("[{key}]"),
            "The keys, in the order their entries were added.",
        ),
        let_("values", format!("[{value}]"), "The values, in that order."),
        fn_(
            "contains",
            format!("key: {key}"),
            "bool".into(),
            "Whether it has an entry for `key`.",
        ),
        fn_(
            "remove",
            format!("key: {key}"),
            format!("{value}?"),
            "Takes the entry for `key` out of a `var` map and gives its value, or `none` when it has none.",
        ),
    ]
}

/// What a list's or a map's operation says on hover: its signature and words, from
/// the table completion lists [T3, A5; lang-core-2]. None for anything else.
fn list_or_map_sig(
    e: &patina_sema::thir::Expr,
    comp: &UnitSig,
    body: &TypedBody,
    cx: &dyn Names,
) -> Option<(Option<String>, Option<String>)> {
    use patina_sema::thir::{ListEdit, ListFn, MapOp, Place};
    let op_of = |list: Ty, name: &str| -> Option<(Option<String>, Option<String>)> {
        let ops = match list {
            Ty::List(item) => list_ops(&list.name(cx), &item.name(cx)),
            Ty::Map(kv) => map_ops(&list.name(cx), &kv.0.name(cx), &kv.1.name(cx)),
            _ => return None,
        };
        let op = ops.into_iter().find(|o| o.name == name)?;
        Some((Some(op.sig), Some(op.doc.into())))
    };
    let var_ty = |i: usize| comp.vars.get(i).map(|v| v.ty);
    // `m[key]` (`, or: x`), `m.remove(key)`, `m.contains(key)`.
    let map_key = |map: Ty, op: MapOp, or: bool| {
        if op != MapOp::Get {
            return op_of(map, map_op_name(op));
        }
        let (_, value) = map.map_types()?;
        Some(if or {
            (
                Some(format!("{}[key, or: x]: {}", map.name(cx), value.name(cx))),
                Some("The value for `key`, or `x` when it has none (worked out only then).".into()),
            )
        } else {
            (
                Some(format!("{}[key]: {}?", map.name(cx), value.name(cx))),
                Some("The value for `key`, or `none` when it has none.".into()),
            )
        })
    };
    match &e.kind {
        ExprKind::ListFn { kind, list, .. } if *kind != ListFn::Others => {
            op_of(list.ty, kind.name())
        }
        ExprKind::Count(list) if matches!(list.ty, Ty::List(_)) => op_of(list.ty, "count"),
        ExprKind::ListEdit { edit, place, .. } => {
            let list = match place {
                Place::Local(id) => body.locals.get(id.0 as usize).map(|l| l.ty),
                Place::Var(i) => var_ty(*i),
                Place::BlockProp(_) => None,
            }?;
            let name = match edit {
                ListEdit::Insert => "insert",
                ListEdit::RemoveAt => "remove",
                ListEdit::Push => "add",
            };
            op_of(list, name)
        }
        ExprKind::ListAt { list, .. } => {
            let item = list.ty.item()?;
            Some((
                Some(format!("{}[i]: {}?", list.ty.name(cx), item.name(cx))),
                Some("The item at place `i`, counted from 0, or `none` outside the list.".into()),
            ))
        }
        ExprKind::ListSet { list, .. } => Some((
            Some(format!("{}[i] = x", list.ty.name(cx))),
            Some("Puts `x` at place `i` of a `var` list, in place of the item there. A place outside the list fails the run at the line.".into()),
        )),
        ExprKind::MapAll { op, var } => op_of(var_ty(*var)?, map_all_name(*op)),
        ExprKind::MapAllOf { op, map } => op_of(map.ty, map_all_name(*op)),
        ExprKind::MapKey { op, var, .. } => map_key(var_ty(*var)?, *op, false),
        ExprKind::MapAt { op, home, or, .. } => {
            let map = match home {
                patina_sema::thir::MapHome::Local(id) => body.locals.get(id.0 as usize)?.ty,
                patina_sema::thir::MapHome::Value(m) => m.ty,
            };
            map_key(map, *op, or.is_some())
        }
        // `ticket.destroy()` [A6; lang-core-4].
        ExprKind::Destroy(v) => Some((
            Some(format!("fn {}.destroy()", v.ty.name(cx))),
            Some(DESTROY_DOC.into()),
        )),
        _ => None,
    }
}

fn map_all_name(op: patina_sema::thir::MapAll) -> &'static str {
    match op {
        patina_sema::thir::MapAll::Count => "count",
        patina_sema::thir::MapAll::Keys => "keys",
        patina_sema::thir::MapAll::Values => "values",
    }
}

fn map_op_name(op: patina_sema::thir::MapOp) -> &'static str {
    match op {
        patina_sema::thir::MapOp::Get => "get",
        patina_sema::thir::MapOp::Remove => "remove",
        patina_sema::thir::MapOp::Contains => "contains",
    }
}

/// The word the host declares `holder`'s kind of item with (`component`, `block`),
/// as its surface profile names it: an attached kind's for what is of no kind.
pub(crate) fn kind_word<'p>(surface: &'p SurfaceProfile, holder: &Holder) -> &'p str {
    match holder.kind().and_then(|k| k.word(surface)) {
        Some(word) => word,
        None => surface
            .kind_words(KindClass::Attached)
            .next()
            .unwrap_or_default(),
    }
}

/// The host's word for the modifier of `class` (`sync`), as its surface profile
/// names it.
pub(crate) fn modifier_word(surface: &SurfaceProfile, class: ModifierClass) -> &str {
    surface
        .modifiers
        .iter()
        .find(|(_, m)| m.class == class)
        .map_or("", |(w, _)| w.as_str())
}

/// How an item of the mod is declared: `component Door`, `block Nightbloom`,
/// `brush Strata`, `gizmo for Hinge` (one declared for a type is named for it), in
/// the host's words `surface` [B1, E1].
pub(crate) fn item_sig(c: &UnitSig, surface: &SurfaceProfile) -> String {
    if c.for_type.is_some() {
        return c.name.clone();
    }
    format!("{} {}", kind_word(surface, &c.holder), c.name)
}

/// An item's doc: its `///` lines; for editor code, also where it runs [E1, E5].
fn item_doc(a: &Analysis, c: &UnitSig) -> Option<String> {
    let mut doc = member_doc(a, &c.file, c.name_range).unwrap_or_default();
    let runs = if c.is(KindClass::Tool) {
        "Editor code: it paints the world in the editor, never in a player's game. Its settings are its options in Tool Options."
    } else if c.is(KindClass::AttachmentFor) {
        "Editor code: it draws handles in the editor on every entity with the component, never in a player's game. It reads the component's settings and its parts' places, not its vars, which are the running game's; a handle's drag sets a setting."
    } else {
        return (!doc.is_empty()).then_some(doc);
    };
    if !doc.is_empty() {
        doc.push_str("\n\n");
    }
    doc.push_str(runs);
    Some(doc)
}

/// A setting as declared: `let density: 0.0..0.2 = 0.02`. A range is its type as
/// written, ends and step [E6].
pub(crate) fn setting_sig(s: &patina_sema::items::SettingSig, cx: &dyn Names) -> String {
    let ty = match &s.range {
        Some(r) => r.text.clone(),
        None => s.ty.name(cx),
    };
    format!("let {}: {ty} = {}", s.name, s.init_text)
}

/// A setting's doc: its tooltip (the comment at the end of its line), then the
/// control it gives: a slider with its ends and notches for a range, and in a brush
/// an option in the editor's Tool Options, an angle in degrees there [E6; rung 16].
pub(crate) fn setting_doc(c: &UnitSig, s: &patina_sema::items::SettingSig) -> Option<String> {
    let mut doc = s.tooltip.clone().unwrap_or_default();
    let place = if c.is(KindClass::Tool) {
        "An option of the brush, in the editor's Tool Options"
    } else if c.is(KindClass::AttachmentFor) {
        // A gizmo reads its component's settings; the inspector edits them.
        "A setting of the component, in the inspector"
    } else {
        "A setting, in the inspector"
    };
    let mut said = place.to_string();
    if let Some(r) = &s.range {
        said.push_str(&format!(
            ": a slider over `{}`, which keeps the value inside",
            r.text
        ));
    }
    if c.is(KindClass::Tool) {
        let unit = match s.ty {
            Ty::Angle => Some("degrees (°)"),
            Ty::Distance => Some("metres (m)"),
            Ty::Time => Some("seconds (s)"),
            _ => None,
        };
        if let Some(unit) = unit {
            said.push_str(&format!(", shown in {unit}"));
        }
    }
    said.push('.');
    if !doc.is_empty() {
        doc.push_str("\n\n");
    }
    doc.push_str(&said);
    Some(doc)
}

/// A var as declared, with the host's modifier that says who else it reaches
/// (`sync(owner) var`), in the host's words `surface`.
pub(crate) fn var_sig(v: &patina_sema::VarSig, cx: &dyn Names, surface: &SurfaceProfile) -> String {
    // bridge(stage 4): the audiences are still Manifold's; stage 4 reads them from
    // the replicate modifier's declared arguments.
    let audience = match v.audience {
        patina_sema::Audience::Server => None,
        patina_sema::Audience::Public => Some(""),
        patina_sema::Audience::Owner => Some("(owner)"),
        patina_sema::Audience::Viewers => Some("(viewers)"),
        patina_sema::Audience::Team(_) => Some("(team)"),
    };
    let word = match audience {
        None => "var".to_string(),
        Some(arg) => format!(
            "{}{arg} var",
            modifier_word(surface, ModifierClass::Replicate)
        ),
    };
    format!("{word} {}: {}", v.name, v.ty.name(cx))
}

pub(crate) fn fn_sig(
    prelude: &patina_sema::HostPrelude,
    c: &UnitSig,
    f: &FnSig,
    cx: &dyn Names,
) -> String {
    let last = f.params.len().wrapping_sub(1);
    let params: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| match p.ty.item() {
            // Any number of values, written as they are declared: a list inside [C12].
            Some(item) if f.rest && i == last => format!("{}: ..{}", p.name, item.name(cx)),
            _ => fn_param(prelude, p, format!("{}: {}", p.name, p.ty.name(cx))),
        })
        .collect();
    let mut s = format!(
        "{}fn {}.{}({})",
        if f.public {
            "pub "
        } else if f.internal {
            "internal "
        } else {
            ""
        },
        c.name,
        f.name,
        params.join(", ")
    );
    if f.ret != Ty::Unit {
        s.push_str(&format!(" -> {}", f.ret.name(cx)));
    }
    if let Some(e) = f.fails {
        s.push_str(&format!(" fails {}", e.name(cx)));
    }
    // The studio marks functions that wait [M2]; until the inlay hint, the hover does.
    if f.waits {
        s.push_str("  // waits");
    }
    s
}

/// The binding `world.block_at(p, as: @kind)` reaches: it is written `block_at`, so
/// completion offers that name alone and hover and signature help say it so [B6;
/// blocks-1].
pub(crate) const BLOCK_AS: &str = "block_as";

/// The binding `player.open_screen(@s, on: block)` reaches in a block's code: it is
/// written `open_screen`, so completion never offers it and hover says it so
/// [screens-text-1].
pub(crate) const OPEN_BLOCK_SCREEN: &str = "open_block_screen";

/// What a property of a block read as a type is (`soil.moisture`): its type and range
/// from the kind's definition, the mod's own or a dependency's [B6; blocks-1].
pub(crate) fn block_of_sig(
    a: &Analysis,
    key: &str,
    name: &str,
    ty: Ty,
) -> (Option<String>, Option<String>) {
    let cx = a.names();
    let sig = format!("let @{key}.{name}: {}", ty.name(&cx));
    let Some(def) = a.assets.block_def(key) else {
        return (Some(sig), None);
    };
    let range = match def
        .properties
        .iter()
        .find(|p| p.name == name)
        .map(|p| &p.kind)
    {
        Some(patina_sema::blocks::PropKind::Int { min, max }) => format!(", from {min} to {max}"),
        _ => String::new(),
    };
    (
        Some(sig),
        Some(format!(
            "A property of `@{key}`{range}, as its definition gives it ({}). It reads as the cell held it when `world.block_at(p, as:)` read it: a read value, not the block.",
            def.file_name()
        )),
    )
}

/// What `block.<name>` is, property `i` of the run's block's definition `def`: its
/// type, its values, and each state and part of its model that switches on it, as
/// the definition gives them [B2; blocks E6]:
///
/// ```text
/// A property of `game:glowcap`, from 0 to 2 (glowcap.block.ron).
///
/// Per state:
/// - `stage 0`: its own model
/// - `stage 2`: light 10 `#40C0FF`, loot `game:glowcap`
///
/// 1 part of its model is drawn only on some of its values.
/// ```
pub(crate) fn block_prop_sig(
    def: &patina_sema::blocks::BlockDef,
    i: usize,
    ty: Ty,
    cx: &dyn Names,
) -> (Option<String>, Option<String>) {
    let Some(p) = def.properties.get(i) else {
        return (None, None);
    };
    let sig = format!("block.{}: {}", p.name, ty.name(cx));
    let values = match &p.kind {
        patina_sema::blocks::PropKind::Int { min, max } => format!(", from {min} to {max}"),
        patina_sema::blocks::PropKind::Bool => String::new(),
        patina_sema::blocks::PropKind::Enum(cases) => format!(", one of {}", cases.join(", ")),
    };
    let mut doc = format!("A property of `{}`{values} ({}).", def.key, def.file_name());
    let states: Vec<String> = def
        .states
        .iter()
        .filter(|s| s.when.names(&p.name))
        .map(|s| format!("- `{}`: {}", s.when.words(), s.changes()))
        .collect();
    if !states.is_empty() {
        doc.push_str("\n\nPer state:\n");
        doc.push_str(&states.join("\n"));
    }
    let parts = def.parts.iter().filter(|w| w.names(&p.name)).count();
    if parts > 0 {
        let (n, are) = match parts {
            1 => ("1 part".to_string(), "is"),
            n => (format!("{n} parts"), "are"),
        };
        doc.push_str(&format!(
            "\n\n{n} of its model {are} drawn only on some of its values."
        ));
    }
    (Some(sig), Some(doc))
}

/// A host parameter's default as the prelude writes it (`none`, `true`, `.chat`), when
/// it has one: a call may leave the parameter out [blocks-1: `by: Player? = none`,
/// `drops: bool = true`].
pub(crate) fn default_text(
    prelude: &patina_sema::HostPrelude,
    p: &patina_sema::prelude::ParamSig,
) -> Option<String> {
    const_text(prelude, p.default.as_ref()?, p.ty)
}

/// A default as code writes it (`""`, `0s`, `@base:stone`, `.chat`): a host
/// parameter's, and a mod's own function's, which a call may leave out
/// [base-lib-3: `group named: string = ""`, `for lasting: time = 0s`].
pub(crate) fn const_text(
    prelude: &patina_sema::HostPrelude,
    c: &patina_sema::items::Const,
    ty: Ty,
) -> Option<String> {
    use patina_sema::items::Const;
    let ty = match ty {
        Ty::Opt(t) => *t,
        t => t,
    };
    Some(match c {
        Const::None => "none".into(),
        Const::Bool(b) => b.to_string(),
        Const::Int(i) => i.to_string(),
        Const::Str(s) => format!("{s:?}"),
        // A tag's value is its engine key; code writes `@ns:tag/a/b` [item 657].
        Const::Asset(k) if prelude.kind_of_asset_type(ty) == Some("tag") => {
            format!("@{}", patina_sema::items::tag_source_key(k))
        }
        Const::Asset(k) => format!("@{k}"),
        Const::Float(bits) => {
            let x = f64::from_bits(*bits);
            let (x, unit) = match ty {
                Ty::Time => (x, "s"),
                Ty::Distance => (x, "m"),
                Ty::Speed => (x, "m/s"),
                Ty::Acceleration => (x, "m/s/s"),
                Ty::Spin => (x.to_degrees(), "deg/s"),
                Ty::Angle => (x.to_degrees(), "deg"),
                Ty::Float => (x, ""),
                _ => return None,
            };
            if unit.is_empty() && x.fract() == 0.0 && x.is_finite() {
                format!("{x:.1}")
            } else {
                format!("{x}{unit}")
            }
        }
        Const::Enum(e, c) => format!(
            ".{}",
            prelude.enums.get(*e as usize)?.cases.get(*c as usize)?
        ),
        Const::Case(c, values) => match ty {
            Ty::Payload(pl) => {
                let (name, fields) = pl.cases.get(*c as usize)?;
                if values.is_empty() {
                    format!(".{name}")
                } else {
                    let mut parts = Vec::new();
                    for (k, (v, (n, t))) in values.iter().zip(fields).enumerate() {
                        let text = const_text(prelude, v, *t)?;
                        parts.push(if k == 0 { text } else { format!("{n}: {text}") });
                    }
                    format!(".{name}({})", parts.join(", "))
                }
            }
            _ => return None,
        },
        Const::Empty => "[:]".into(),
        _ => return None,
    })
}

/// A mod's own function's parameter as a signature writes it, its default when it
/// has one (`group named: string = ""` reads `named: string = ""`).
pub(crate) fn fn_param(
    prelude: &patina_sema::HostPrelude,
    p: &patina_sema::items::HandlerParam,
    text: String,
) -> String {
    match p
        .default
        .as_ref()
        .and_then(|d| const_text(prelude, d, p.ty))
    {
        Some(d) => format!("{text} = {d}"),
        None => text,
    }
}

/// A host parameter as a signature writes it: `by: Player? = none`.
pub(crate) fn host_param(
    prelude: &patina_sema::HostPrelude,
    p: &patina_sema::prelude::ParamSig,
    cx: &dyn Names,
) -> String {
    match default_text(prelude, p) {
        Some(d) => format!("{}: {} = {d}", p.name, p.ty.name(cx)),
        None => format!("{}: {}", p.name, p.ty.name(cx)),
    }
}

pub(crate) fn host_sig(
    m: &patina_sema::prelude::HostMember,
    cx: &patina_sema::CheckCx<'_>,
) -> String {
    let on = match m.receiver {
        Ty::Unit => String::new(),
        r => format!("{}.", r.name(cx)),
    };
    match m.kind {
        patina_sema::prelude::MemberKind::Let => {
            format!("let {on}{}: {}", m.name, m.result.name(cx))
        }
        patina_sema::prelude::MemberKind::Set => {
            let ty = m.params.first().map_or(String::new(), |p| p.ty.name(cx));
            format!("set {on}{}: {ty}", m.name)
        }
        patina_sema::prelude::MemberKind::Fn => {
            let params: Vec<String> = m
                .params
                .iter()
                .map(|p| host_param(cx.prelude, p, cx))
                .collect();
            let mut s = format!("fn {on}{}({})", m.name, params.join(", "));
            if m.result != Ty::Unit {
                s.push_str(&format!(" -> {}", m.result.name(cx)));
            }
            if let Some(e) = m.fails {
                s.push_str(&format!(" fails {}", e.name(cx)));
            }
            // A fill is only waited, as a function that waits is marked [M2;
            // world-fill].
            if m.target.as_deref() == Some(patina_sema::check::WORLD_FILL) {
                s.push_str("  // waits: `wait world.fill(…)`");
            }
            s
        }
    }
}

pub(crate) fn event_sig(e: &patina_sema::items::EventDecl, cx: &dyn Names) -> String {
    let params: Vec<String> = e
        .params
        .iter()
        .map(|(n, t)| format!("{n}: {}", t.name(cx)))
        .collect();
    format!(
        "{}event {}({})",
        if e.public { "pub " } else { "" },
        e.name,
        params.join(", ")
    )
}

/// A function the author wrote, not one the compiler made (a handler's code that
/// waits, another entity's read of a var, a call held for a spawn), whose name's
/// range is someone else's.
pub(crate) fn written(f: &FnSig) -> bool {
    f.of_handler.is_none() && f.getter.is_none() && f.held.is_none()
}

/// The event a handler hears: the mod's own (`on hinge.opened`), or the host's.
fn handler_event(a: &Analysis, h: &patina_sema::HandlerSig) -> Option<(String, Option<String>)> {
    let cx = a.names();
    if let Some((comp, event)) = &h.script {
        let c = a.components.iter().find(|c| c.name == *comp)?;
        let e = c.events.iter().find(|e| e.name == *event)?;
        return Some((event_sig(e, &cx), member_doc(a, &c.file, e.name_range)));
    }
    let e = a.prelude.events.iter().find(|e| e.id == h.event_id)?;
    let params: Vec<String> = e
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, p.ty.name(&cx)))
        .collect();
    Some((
        format!("event {}({})", e.name, params.join(", ")),
        Some(e.doc.clone()),
    ))
}

/// A function's doc: its `///` lines, in the file its code is in.
pub(crate) fn fn_doc(a: &Analysis, c: &UnitSig, f: &FnSig) -> Option<String> {
    let file = f
        .default_of
        .as_ref()
        .map_or(c.file.as_str(), |d| d.file.as_str());
    member_doc(a, file, f.name_range)
}

/// The doc of the declaration whose name is at `name`, in `file` (spec C-L2): its
/// `///` lines, as the checker reads them (`ast::doc_before`); else the `//` lines
/// right above it, as the host prelude documents its members and the examples
/// their declarations.
pub(crate) fn member_doc(a: &Analysis, file: &str, name: TextRange) -> Option<String> {
    let (_, text, parse) = a.files.iter().find(|(p, ..)| p == file)?;
    let path = path_to(&parse.tree, name.start);
    // The declaration is the node holding the `Name`, its container the one above.
    let at = path.iter().rposition(|n| n.kind == SyntaxKind::Name)?;
    let (container, node) = (path.get(at.checked_sub(2)?)?, path.get(at.checked_sub(1)?)?);
    if let Some(doc) = ast::doc_before(container, node) {
        return Some(doc);
    }
    // Where the declaration's own code starts: a comment may be inside its node.
    let mut start = None;
    each_token(node, &mut |t| {
        if start.is_none() && !t.kind.is_trivia() && t.kind != SyntaxKind::Newline {
            start = Some(t.range.start);
        }
    });
    let doc = comment_above(text, start?);
    (!doc.is_empty()).then_some(doc)
}

/// The `//` lines just above the line holding `offset`, joined.
fn comment_above(text: &str, offset: u32) -> String {
    let before = &text[..offset as usize];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    if !before[line_start..].trim().is_empty() {
        return String::new();
    }
    let mut lines: Vec<&str> = Vec::new();
    for line in before[..line_start].lines().rev() {
        match line.trim().strip_prefix("//") {
            Some(c) => lines.push(c.trim_start_matches('/').trim()),
            None => break,
        }
    }
    lines.reverse();
    lines.join(" ")
}

/// The declaration a name in the tree stands for, as a signature and its doc.
fn name_sig(a: &Analysis, rel: &str, tok: &SyntaxToken) -> Option<(String, Option<String>)> {
    let cx = a.names();
    // A member's own name, in its declaration.
    for c in a
        .components
        .iter()
        .filter(|c| c.file == rel && c.foreign.is_none())
    {
        if c.name_range == tok.range {
            return Some((item_sig(c, &a.prelude.surface), item_doc(a, c)));
        }
        if let Some(v) = c.vars.iter().find(|v| v.name_range == tok.range) {
            return Some((
                var_sig(v, &cx, &a.prelude.surface),
                member_doc(a, rel, v.name_range),
            ));
        }
        if let Some(s) = c.settings.iter().find(|s| s.name_range == tok.range) {
            return Some((setting_sig(s, &cx), setting_doc(c, s)));
        }
        if let Some(f) = c
            .fns
            .iter()
            .find(|f| written(f) && f.name_range == tok.range)
        {
            return Some((fn_sig(&a.prelude, c, f, &cx), fn_doc(a, c, f)));
        }
        if let Some(e) = c.events.iter().find(|e| e.name_range == tok.range) {
            return Some((event_sig(e, &cx), member_doc(a, rel, e.name_range)));
        }
        if let Some(n) = c.needs.iter().find(|n| n.name_range == tok.range) {
            return Some((format!("needs {}: {}", n.name, n.component), None));
        }
        // The event a handler hears (`on use(…)`, `on hinge.opened`).
        if let Some(h) = c
            .handlers
            .iter()
            .find(|h| h.event_range.contains(tok.range.start))
        {
            return handler_event(a, h);
        }
    }
    // A type, wherever it is named: a component or block (not the holder of a
    // struct's functions, which has the struct's name).
    let name = tok.text.as_str();
    if let Some(c) = a.components.iter().find(|c| {
        c.name == name
            && (c.is_attached()
                || c.is(KindClass::PerHandle)
                || c.is(KindClass::PerHandleWithState))
    }) {
        let doc = (c.foreign.is_none())
            .then(|| member_doc(a, &c.file, c.name_range))
            .flatten();
        return Some((item_sig(c, &a.prelude.surface), doc));
    }
    // A type alias, as it is declared [F12].
    if let Some(t) = a.prelude.alias(name) {
        let doc = t
            .origin
            .is_none()
            .then(|| member_doc(a, &t.file, t.name_range))
            .flatten();
        let public = if t.public { "pub " } else { "" };
        return Some((format!("{public}type {} = {}", t.name, t.written), doc));
    }
    if let Some(s) = a.prelude.structs.iter().rev().find(|s| s.name == name) {
        let fields: Vec<String> = s
            .shape()
            .fields
            .iter()
            .map(|(n, t)| format!("    {n}: {}", t.name(&cx)))
            .collect();
        let doc = (!s.file.is_empty())
            .then(|| member_doc(a, &s.file, s.name_range))
            .flatten();
        return Some((
            format!("struct {} {{\n{}\n}}", s.name, fields.join("\n")),
            doc,
        ));
    }
    if let Some(t) = a.prelude.traits.iter().rev().find(|t| t.name == name) {
        let fns: Vec<String> = t.fns.iter().map(|f| format!("    fn {}", f.name)).collect();
        let doc = (!t.file.is_empty())
            .then(|| member_doc(a, &t.file, t.name_range))
            .flatten();
        return Some((format!("trait {} {{\n{}\n}}", t.name, fns.join("\n")), doc));
    }
    if let Some(e) = a.prelude.enums.iter().find(|e| e.name == name) {
        return Some((
            format!("enum {} {{ {} }}", e.name, e.cases.join(", ")),
            None,
        ));
    }
    if a.amounts.iter().any(|x| x == name) {
        let word = a.prelude.surface.kind_words(KindClass::Conserved).next();
        return Some((format!("{} {name}", word.unwrap_or_default()), None));
    }
    if let Some(t) = a.prelude.types.iter().find(|t| t.name == name) {
        return Some((format!("host type {}", t.name), None));
    }
    None
}

/// A range's operator: `..`, `until` or `down_to` between its ends, or `step` after
/// a range [T4]. None for any other expression.
fn range_op(n: &SyntaxNode) -> Option<&SyntaxToken> {
    if n.kind != SyntaxKind::BinaryExpr {
        return None;
    }
    n.children.iter().find_map(|c| match c {
        SyntaxElement::Token(t)
            if t.kind != SyntaxKind::Str
                && matches!(t.text.as_str(), ".." | "until" | "down_to" | "step") =>
        {
            Some(t)
        }
        _ => None,
    })
}

/// A range under the cursor (`1..20`, `0 until n`, `3 down_to 1`, `0..100 step 10`):
/// which way it counts and whether its end is included [T4]. A range with a step is
/// said whole, from its range's operator or its `step`.
fn range_note(tree: &SyntaxNode, text: &str, offset: u32) -> Option<(TextRange, String)> {
    let path = path_to(tree, offset);
    let at = path.iter().rposition(|n| range_op(n).is_some())?;
    let node = path[at];
    let op = range_op(node)?;
    // The cursor on the operator, or on the range as a whole (not inside one side).
    let in_side = node
        .nodes()
        .any(|b| holds(b.range, offset) && !b.range.is_empty())
        && !holds(op.range, offset);
    if in_side {
        return None;
    }
    let side = |from: u32, to: u32| text.get(from as usize..to as usize).map(str::trim);
    // The `step` over the range, when it has one, and the range itself.
    let (range, step) = if op.text == "step" {
        (node.nodes().next()?, Some(node))
    } else {
        let outer = at.checked_sub(1).map(|p| path[p]).filter(|o| {
            range_op(o).is_some_and(|t| t.text == "step")
                && o.nodes().next().is_some_and(|l| l.range == node.range)
        });
        (node, outer)
    };
    let whole = step.unwrap_or(range);
    let size = match step {
        Some(s) => Some(side(range_op(s)?.range.end, s.range.end)?),
        None => None,
    };
    let Some(r) = range_op(range).filter(|t| t.text != "step") else {
        // `kept step 2`: a range kept in a local, every so many of its values.
        let kept = side(range.range.start, range.range.end)?;
        let size = size?;
        return Some((
            whole.range,
            format!("`{kept} step {size}` counts over `{kept}` in steps of `{size}`"),
        ));
    };
    let lo = side(range.range.start, r.range.start)?;
    let hi = side(r.range.end, range.range.end)?;
    let (written, counts, end) = match r.text.as_str() {
        "until" => (
            format!("{lo} until {hi}"),
            format!("counts from `{lo}` up to `{hi}`"),
            format!("**not including** `{hi}`"),
        ),
        "down_to" => (
            format!("{lo} down_to {hi}"),
            format!("counts down from `{lo}` to `{hi}`"),
            format!("**including** `{hi}`"),
        ),
        _ => (
            format!("{lo}..{hi}"),
            format!("counts from `{lo}` to `{hi}`"),
            format!("**including** `{hi}`"),
        ),
    };
    let note = match size {
        None => format!("`{written}` {counts}, {end}"),
        // An end that is included is reached only when a step lands on it.
        Some(size) if r.text == "until" => {
            format!("`{written} step {size}` {counts} in steps of `{size}`, {end}")
        }
        Some(size) => format!(
            "`{written} step {size}` {counts} in steps of `{size}`, {end} when a step lands on it"
        ),
    };
    Some((whole.range, note))
}

/// A declaration named by what it is, for one in a file the mod doesn't hold: the
/// host's prelude, or a dependency's own files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decl {
    /// A type: a component or block, a struct, an enum, a trait, an amount, a data
    /// kind, a host type.
    Type(String),
    /// A type's member: a component's var, setting, function, event or need; a
    /// struct's field; a trait's function; a host member on that type (`Player.tell`).
    Member(String, String),
    /// A host member on no type (`play_sound`).
    Global(String),
    /// An enum's case.
    Case(String, String),
    /// A host event (`use`).
    Event(String),
}

/// Where a declaration is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// A file of the mod, and the name's range in it.
    Mod(String, TextRange),
    /// The host's prelude.
    Prelude(Decl),
    /// The dependency `module`.
    Dep(String, Decl),
}

/// Where what is under the cursor is declared: a file of the mod, the host's
/// prelude, or a dependency.
pub fn definition(a: &Analysis, rel: &str, _text: &str, offset: u32) -> Option<Place> {
    let found = match target(a, rel, offset)? {
        Target::Local(body, i) => Some((rel.to_string(), body.locals[i].range)),
        Target::Emit(body, event, _) => {
            let c = &a.components[body.component_index as usize];
            c.events.get(event).map(|e| (c.file.clone(), e.name_range))
        }
        Target::Expr(e, body) => match expr_def(a, e, body, rel) {
            Some(found) => Some(found),
            None => return elsewhere_expr(a, e),
        },
        Target::Case(ty, tok) => {
            let (name, _) = cases_of(a, ty)?;
            match enum_case_def(a, &name, &tok.text) {
                Some(found) => Some(found),
                None => return elsewhere(a, &name, Decl::Case(name.clone(), tok.text.clone())),
            }
        }
        // A declaration's own name is where it is declared.
        Target::Name(tok) => {
            if is_decl(a, rel, tok) {
                Some((rel.to_string(), tok.range))
            } else if let Some(found) = name_def(a, &tok.text) {
                Some(found)
            } else if let Some(h) = handler_at(a, rel, tok) {
                return handler_place(a, h);
            } else {
                return elsewhere(a, &tok.text, Decl::Type(tok.text.clone()));
            }
        }
    }?;
    if a.files[..a.own_files].iter().any(|(p, ..)| *p == found.0) {
        return Some(Place::Mod(found.0, found.1));
    }
    // A dependency's surface, as the mod sees it: the declaration is the
    // dependency's.
    let module = found
        .0
        .strip_prefix("deps/")?
        .strip_suffix(".pta")?
        .to_string();
    let tree = &a.files.iter().find(|(p, ..)| *p == found.0)?.2.tree;
    let decl = decl_at(tree, found.1)?;
    Some(Place::Dep(module, decl))
}

/// The handler whose event `tok` names (`on use`, `on hinge.opened`).
fn handler_at<'a>(
    a: &'a Analysis,
    rel: &str,
    tok: &SyntaxToken,
) -> Option<&'a patina_sema::HandlerSig> {
    a.components
        .iter()
        .filter(|c| c.file == rel && c.foreign.is_none())
        .flat_map(|c| &c.handlers)
        .find(|h| h.event_range.contains(tok.range.start) || h.event_range.end == tok.range.end)
}

/// Where the event a handler hears is declared: the mod's (`on hinge.opened`), or
/// the host's.
fn handler_place(a: &Analysis, h: &patina_sema::HandlerSig) -> Option<Place> {
    if let Some((comp, event)) = &h.script {
        let c = a.components.iter().find(|c| c.name == *comp)?;
        let e = c.events.iter().find(|e| e.name == *event)?;
        return match &c.foreign {
            None => Some(Place::Mod(c.file.clone(), e.name_range)),
            Some(m) => Some(Place::Dep(
                m.clone(),
                Decl::Member(c.name.clone(), e.name.clone()),
            )),
        };
    }
    let e = a.prelude.events.iter().find(|e| e.id == h.event_id)?;
    Some(Place::Prelude(Decl::Event(e.name.clone())))
}

/// A declaration of no file of the mod: a dependency's when one declares the type
/// `owner` (X1), else the host's.
fn elsewhere(a: &Analysis, owner: &str, decl: Decl) -> Option<Place> {
    if let Some(m) = a.prelude.origins.get(owner) {
        return Some(Place::Dep(m.clone(), decl));
    }
    if let Some(c) = a.components.iter().find(|c| c.name == owner)
        && let Some(m) = &c.foreign
    {
        return Some(Place::Dep(m.clone(), decl));
    }
    let host = a.prelude.types.iter().any(|t| t.name == owner)
        || a.prelude.enums.iter().any(|e| e.name == owner)
        || a.prelude
            .structs
            .iter()
            .any(|s| s.name == owner && s.file.is_empty())
        || a.prelude
            .traits
            .iter()
            .any(|t| t.name == owner && t.file.is_empty());
    host.then_some(Place::Prelude(decl))
}

/// What an expression names, declared outside the mod's files: a host member, a
/// host or dependency type's case or field.
fn elsewhere_expr(a: &Analysis, e: &patina_sema::thir::Expr) -> Option<Place> {
    let cx = a.names();
    match &e.kind {
        ExprKind::HostCall { binding, .. } => {
            let m = a
                .prelude
                .members
                .iter()
                .chain(&a.prelude.globals)
                .find(|m| m.id == *binding)?;
            Some(Place::Prelude(match m.receiver {
                Ty::Unit => Decl::Global(m.name.clone()),
                r => Decl::Member(r.name(&cx), m.name.clone()),
            }))
        }
        ExprKind::EnumCase(en, case) => {
            let e_sig = a.prelude.enums.get(*en as usize)?;
            let case = e_sig.cases.get(*case as usize)?;
            elsewhere(a, &e_sig.name, Decl::Case(e_sig.name.clone(), case.clone()))
        }
        ExprKind::CaseValue { case, .. } => {
            let Ty::Payload(p) = e.ty else { return None };
            let case = p.cases.get(*case as usize)?;
            elsewhere(a, &p.name, Decl::Case(p.name.clone(), case.0.clone()))
        }
        ExprKind::Field { base, index } => {
            let Ty::Struct(s) = base.ty else { return None };
            let field = s.fields.get(*index)?;
            elsewhere(a, &s.name, Decl::Member(s.name.clone(), field.0.clone()))
        }
        ExprKind::TraitCall { trait_id, name, .. } => {
            let t = a.prelude.traits.get(*trait_id as usize)?;
            elsewhere(a, &t.name, Decl::Member(t.name.clone(), name.clone()))
        }
        ExprKind::Call {
            component, func, ..
        }
        | ExprKind::Start {
            component, func, ..
        }
        | ExprKind::RemoteCall {
            component, func, ..
        } => {
            let c = a.components.get(*component as usize)?;
            let f = c.fns.get(*func)?;
            Some(Place::Dep(
                c.foreign.clone()?,
                Decl::Member(c.name.clone(), f.name.clone()),
            ))
        }
        ExprKind::NeedVar { component, var } => {
            let c = a.components.get(*component as usize)?;
            let v = c.vars.get(*var)?;
            Some(Place::Dep(
                c.foreign.clone()?,
                Decl::Member(c.name.clone(), v.name.clone()),
            ))
        }
        ExprKind::NeedSetting { component, setting } => {
            let c = a.components.get(*component as usize)?;
            let s = c.settings.get(*setting)?;
            Some(Place::Dep(
                c.foreign.clone()?,
                Decl::Member(c.name.clone(), s.name.clone()),
            ))
        }
        ExprKind::StructLit { .. } => {
            let Ty::Struct(s) = e.ty else { return None };
            elsewhere(a, &s.name, Decl::Type(s.name.clone()))
        }
        _ => {
            // A value of a type declared elsewhere: the type.
            let name = e.ty.name(&cx);
            elsewhere(a, &name, Decl::Type(name.clone()))
        }
    }
}

/// The declaration whose name is at `range` in `tree`, by what it is.
pub fn decl_at(tree: &SyntaxNode, range: TextRange) -> Option<Decl> {
    let sf = SourceFile::cast(tree)?;
    // The host's declarations (`component`, `amount`): each a type, with members.
    for c in sf.kind_items() {
        let Some(name) = c.name() else { continue };
        if name.range == range {
            return Some(Decl::Type(name.text.clone()));
        }
        for m in c.members() {
            if let Some(n) = member_name(m)
                && n.range == range
            {
                return Some(Decl::Member(name.text.clone(), n.text.clone()));
            }
        }
    }
    for s in sf.structs() {
        let Some(name) = s.name() else { continue };
        if name.range == range {
            return Some(Decl::Type(name.text.clone()));
        }
        if let Some(f) = s
            .fields()
            .filter_map(|f| f.name())
            .find(|f| f.range == range)
        {
            return Some(Decl::Member(name.text.clone(), f.text.clone()));
        }
    }
    for e in sf.enums() {
        let Some(name) = e.name() else { continue };
        if name.range == range {
            return Some(Decl::Type(name.text.clone()));
        }
        if let Some(c) = e
            .cases()
            .filter_map(|c| c.name())
            .find(|c| c.range == range)
        {
            return Some(Decl::Case(name.text.clone(), c.text.clone()));
        }
    }
    for t in sf.traits() {
        let Some(name) = t.name() else { continue };
        if name.range == range {
            return Some(Decl::Type(name.text.clone()));
        }
        if let Some(f) = t.fns().filter_map(|f| f.name()).find(|f| f.range == range) {
            return Some(Decl::Member(name.text.clone(), f.text.clone()));
        }
    }
    None
}

fn member_name(m: ast::Member<'_>) -> Option<&SyntaxToken> {
    match m {
        ast::Member::Var(v) => v.name(),
        ast::Member::Setting(s) => s.name(),
        ast::Member::Needs(n) => n.name(),
        ast::Member::Event(e) => e.name(),
        ast::Member::Fn(f) => f.name(),
        ast::Member::Handler(_) | ast::Member::Upgrade(_) => None,
    }
}

/// Where `decl` is declared in `tree` (the host's prelude, a dependency's script):
/// its name's range.
pub fn find_decl(tree: &SyntaxNode, decl: &Decl) -> Option<TextRange> {
    let sf = SourceFile::cast(tree)?;
    let named = |t: Option<&SyntaxToken>, n: &str| t.filter(|t| t.text == n).map(|t| t.range);
    match decl {
        Decl::Type(n) => sf
            .kind_items()
            .find_map(|c| named(c.name(), n))
            .or_else(|| sf.structs().find_map(|s| named(s.name(), n)))
            .or_else(|| sf.enums().find_map(|e| named(e.name(), n)))
            .or_else(|| sf.traits().find_map(|t| named(t.name(), n)))
            .or_else(|| {
                sf.host_items()
                    .filter(|h| h.kind() == Some(ast::HostKind::Type))
                    .find_map(|h| named(h.names().first().copied(), n))
            }),
        Decl::Member(owner, n) => {
            let in_component = sf
                .kind_items()
                .filter(|c| c.name().is_some_and(|x| x.text == *owner))
                .flat_map(|c| c.members())
                .find_map(|m| named(member_name(m), n));
            in_component
                .or_else(|| {
                    sf.structs()
                        .filter(|s| s.name().is_some_and(|x| x.text == *owner))
                        .flat_map(|s| s.fields())
                        .find_map(|f| named(f.name(), n))
                })
                .or_else(|| {
                    sf.traits()
                        .filter(|t| t.name().is_some_and(|x| x.text == *owner))
                        .flat_map(|t| t.fns())
                        .find_map(|f| named(f.name(), n))
                })
                .or_else(|| {
                    sf.host_items()
                        .filter(|h| {
                            matches!(
                                h.kind(),
                                Some(ast::HostKind::Fn | ast::HostKind::Let | ast::HostKind::Set)
                            )
                        })
                        .filter(|h| h.has_receiver())
                        .find_map(|h| match h.names().as_slice() {
                            [r, m] if r.text == *owner && m.text == *n => Some(m.range),
                            _ => None,
                        })
                })
        }
        Decl::Global(n) => sf
            .host_items()
            .filter(|h| matches!(h.kind(), Some(ast::HostKind::Fn | ast::HostKind::Let)))
            .filter(|h| !h.has_receiver())
            .find_map(|h| named(h.names().first().copied(), n)),
        Decl::Case(owner, n) => sf
            .enums()
            .filter(|e| e.name().is_some_and(|x| x.text == *owner))
            .flat_map(|e| e.cases())
            .find_map(|c| named(c.name(), n)),
        Decl::Event(n) => sf
            .host_items()
            .filter(|h| h.kind() == Some(ast::HostKind::Event))
            .find_map(|h| named(h.names().first().copied(), n)),
    }
}

fn expr_def(
    a: &Analysis,
    e: &patina_sema::thir::Expr,
    body: &TypedBody,
    rel: &str,
) -> Option<(String, TextRange)> {
    let comp = &a.components[body.component_index as usize];
    let member = |c: &UnitSig, r: TextRange| Some((c.file.clone(), r));
    match &e.kind {
        ExprKind::Local(id) => Some((rel.to_string(), body.locals.get(id.0 as usize)?.range)),
        ExprKind::Var(i)
        | ExprKind::AmountVar { var: i, .. }
        | ExprKind::MapKey { var: i, .. }
        | ExprKind::MapAll { var: i, .. } => member(comp, comp.vars.get(*i)?.name_range),
        ExprKind::Setting(i) => member(comp, comp.settings.get(*i)?.name_range),
        ExprKind::Need(i) => member(comp, comp.needs.get(*i as usize)?.name_range),
        ExprKind::NeedVar { component, var } => {
            let c = a.components.get(*component as usize)?;
            member(c, c.vars.get(*var)?.name_range)
        }
        ExprKind::NeedSetting { component, setting } => {
            let c = a.components.get(*component as usize)?;
            member(c, c.settings.get(*setting)?.name_range)
        }
        ExprKind::Call {
            component, func, ..
        }
        | ExprKind::Start {
            component, func, ..
        }
        | ExprKind::RemoteCall {
            component, func, ..
        } => {
            let c = a.components.get(*component as usize)?;
            let f = c.fns.get(*func)?;
            match &f.default_of {
                // A trait's default: its code is the trait's.
                Some(d) => Some((
                    d.file.clone(),
                    trait_fn_range(a, &d.file, &d.trait_name, &f.name)?,
                )),
                None => member(c, f.name_range),
            }
        }
        ExprKind::TraitCall { trait_id, name, .. } => {
            let t = a.prelude.traits.get(*trait_id as usize)?;
            Some((t.file.clone(), trait_fn_range(a, &t.file, &t.name, name)?))
        }
        ExprKind::EnumCase(en, case) => {
            let e_sig = a.prelude.enums.get(*en as usize)?;
            let case = e_sig.cases.get(*case as usize)?;
            enum_case_def(a, &e_sig.name, case)
        }
        ExprKind::CaseValue { case, .. } => {
            let name = e.ty.name(&a.names());
            let Ty::Payload(p) = e.ty else { return None };
            let case = p.cases.get(*case as usize)?;
            enum_case_def(a, &name, &case.0)
        }
        ExprKind::Field { base, index } => {
            let Ty::Struct(s) = base.ty else { return None };
            struct_field_def(a, &s.name, *index)
        }
        ExprKind::StructLit { .. } => {
            let Ty::Struct(s) = e.ty else { return None };
            name_def(a, &s.name)
        }
        ExprKind::Query { of, .. } => match of {
            QueryOf::Trait(t) => name_def(a, &a.prelude.traits.get(*t as usize)?.name),
            QueryOf::Component(c) => name_def(a, &a.components.get(*c as usize)?.name),
        },
        ExprKind::AddComponent { component, .. } => {
            name_def(a, &a.components.get(*component as usize)?.name)
        }
        _ => None,
    }
}

/// A mod's own declaration of the type `name`.
fn name_def(a: &Analysis, name: &str) -> Option<(String, TextRange)> {
    if let Some(c) = a.components.iter().find(|c| {
        c.name == name && c.foreign.is_none() && (c.is_attached() || c.is(KindClass::PerHandle))
    }) {
        return Some((c.file.clone(), c.name_range));
    }
    if let Some(s) = a
        .prelude
        .structs
        .iter()
        .find(|s| s.name == name && !s.file.is_empty())
    {
        return Some((s.file.clone(), s.name_range));
    }
    if let Some(t) = a
        .prelude
        .traits
        .iter()
        .find(|t| t.name == name && !t.file.is_empty())
    {
        return Some((t.file.clone(), t.name_range));
    }
    // Enums and the host's declarations with no signature (`amount`) are found in
    // the trees.
    for (path, _, parse) in &a.files[..a.own_files] {
        let sf = SourceFile::cast(&parse.tree)?;
        for n in sf
            .enums()
            .filter_map(|e| e.name())
            .chain(sf.kind_items().filter_map(|x| x.name()))
        {
            if n.text == name {
                return Some((path.clone(), n.range));
            }
        }
    }
    None
}

fn enum_case_def(a: &Analysis, enum_name: &str, case: &str) -> Option<(String, TextRange)> {
    for (path, _, parse) in &a.files[..a.own_files] {
        let sf = SourceFile::cast(&parse.tree)?;
        for e in sf
            .enums()
            .filter(|e| e.name().is_some_and(|n| n.text == enum_name))
        {
            if let Some(n) = e.cases().filter_map(|c| c.name()).find(|n| n.text == case) {
                return Some((path.clone(), n.range));
            }
        }
    }
    None
}

pub(crate) fn struct_field_def(
    a: &Analysis,
    struct_name: &str,
    index: usize,
) -> Option<(String, TextRange)> {
    let s = a
        .prelude
        .structs
        .iter()
        .find(|s| s.name == struct_name && !s.file.is_empty())?;
    let (path, _, parse) = a.files.iter().find(|(p, ..)| *p == s.file)?;
    let sf = SourceFile::cast(&parse.tree)?;
    let item = sf
        .structs()
        .find(|x| x.name().is_some_and(|n| n.text == struct_name))?;
    let field = item.fields().nth(index)?.name()?;
    Some((path.clone(), field.range))
}

fn trait_fn_range(a: &Analysis, file: &str, trait_name: &str, fn_name: &str) -> Option<TextRange> {
    let (_, _, parse) = a.files.iter().find(|(p, ..)| p == file)?;
    let sf = SourceFile::cast(&parse.tree)?;
    let t = sf
        .traits()
        .find(|t| t.name().is_some_and(|n| n.text == trait_name))?;
    let f = t
        .fns()
        .filter_map(|f| f.name())
        .find(|n| n.text == fn_name)?;
    Some(f.range)
}
