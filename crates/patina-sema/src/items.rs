//! Item trees and signatures: what each file declares, without bodies. An edit inside
//! a body leaves its file's [`shape`](FileItems::shape) unchanged, so nothing that
//! depends only on signatures is recomputed (docs/compiler-architecture.md, "The
//! database").

use patina_host::{BindingId, FNV_OFFSET, Prelude, fnv1a};
use patina_syntax::ast::{self, ExprKind, Member};
use patina_syntax::{SyntaxKind, SyntaxNode, TextRange};

use crate::diag::Diagnostic;
use crate::ty::Ty;

/// Who a var's value is sent to [C4].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Audience {
    /// A plain `var`: the server only.
    Server,
    /// `sync`: everyone who can see the entity.
    Public,
    /// `sync(owner)`: the owning player.
    Owner,
}

impl Audience {
    /// The part suffix the engine names it by (host-api, "Components compile to parts").
    pub fn part_suffix(self) -> Option<&'static str> {
        match self {
            Audience::Server => None,
            Audience::Public => Some("public"),
            Audience::Owner => Some("owner"),
        }
    }
}

/// A constant starting value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Const {
    Int(i64),
    Bool(bool),
    Str(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarSig {
    pub name: String,
    pub name_range: TextRange,
    pub ty: Ty,
    pub audience: Audience,
    pub init: Const,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerParam {
    pub name: String,
    pub name_range: TextRange,
    /// The type the handler sees: the filter when one is named, else the event's.
    pub ty: Ty,
    /// A narrower type than the event's: the handler runs only for those [D21].
    pub filter: Option<Ty>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandlerSig {
    pub event: String,
    pub event_id: BindingId,
    pub event_range: TextRange,
    pub params: Vec<HandlerParam>,
    /// `Counter.use`: the handler's qualified name, its identity across edits.
    pub qualified: String,
    /// The handler's place among its component's members (for the body query).
    pub member_index: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentSig {
    pub name: String,
    pub name_range: TextRange,
    pub file: String,
    pub vars: Vec<VarSig>,
    pub handlers: Vec<HandlerSig>,
}

impl ComponentSig {
    pub fn var(&self, name: &str) -> Option<(usize, &VarSig)> {
        self.vars.iter().enumerate().find(|(_, v)| v.name == name)
    }
}

/// One file's items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileItems {
    pub components: Vec<ComponentSig>,
    pub diagnostics: Vec<Diagnostic>,
}

impl FileItems {
    /// A hash of the items' shape: names, types, audiences, starting values, handler
    /// headers. Ranges and bodies are left out.
    pub fn shape(&self) -> u64 {
        let mut h = FNV_OFFSET;
        let mut put = |s: &str| h = fnv1a(s.as_bytes(), fnv1a(b"\x1f", h));
        for c in &self.components {
            put("component");
            put(&c.name);
            for v in &c.vars {
                put(&v.name);
                put(&format!("{:?}{:?}{:?}", v.ty, v.audience, v.init));
            }
            for hd in &c.handlers {
                put(&hd.qualified);
                for p in &hd.params {
                    put(&p.name);
                    put(&format!("{:?}{:?}", p.ty, p.filter));
                }
            }
        }
        for d in &self.diagnostics {
            put(d.code);
            put(&d.message);
        }
        h
    }
}

fn is_capitalized(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// The item tree and signatures of one parsed file.
pub fn file_items(file: &str, tree: &SyntaxNode, prelude: &Prelude) -> FileItems {
    let mut out = FileItems::default();
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return out;
    };
    for comp in sf.components() {
        let Some(name) = comp.name() else { continue };
        if !is_capitalized(&name.text) {
            let fixed = capitalize(&name.text);
            out.diagnostics.push(
                Diagnostic::error(
                    "P0401",
                    name.range,
                    format!("component names are Capitalized: `{}`", name.text),
                )
                .help("types and components start with a capital letter; values, fields and functions with a small one")
                .fix(format!("rename it `{fixed}`"), name.range, fixed),
            );
        }
        let mut sig = ComponentSig {
            name: name.text.clone(),
            name_range: name.range,
            file: file.to_string(),
            vars: Vec::new(),
            handlers: Vec::new(),
        };
        let mut seen: Vec<(String, TextRange)> = Vec::new();
        for (member_index, member) in comp.members().enumerate() {
            match member {
                Member::Var(v) => {
                    if let Some(var) = var_sig(v, &mut out.diagnostics) {
                        if let Some((_, first)) = seen.iter().find(|(n, _)| *n == var.name) {
                            out.diagnostics.push(
                                Diagnostic::error(
                                    "P0402",
                                    var.name_range,
                                    format!("`{}` already belongs to `{}`", var.name, sig.name),
                                )
                                .label(*first, "declared here first"),
                            );
                            continue;
                        }
                        seen.push((var.name.clone(), var.name_range));
                        sig.vars.push(var);
                    }
                }
                Member::Setting(s) => {
                    out.diagnostics.push(
                        Diagnostic::error(
                            "P0901",
                            s.range(),
                            "settings (`let` in a component) aren't supported by this compiler yet",
                        )
                        .help("use a `var` for now"),
                    );
                }
                Member::Handler(h) => {
                    if let Some(hs) = handler_sig(
                        &sig.name,
                        h,
                        member_index,
                        prelude,
                        &sig.vars,
                        &mut out.diagnostics,
                    ) {
                        if let Some(first) = sig.handlers.iter().find(|x| x.event == hs.event) {
                            out.diagnostics.push(
                                Diagnostic::error(
                                    "P0403",
                                    hs.event_range,
                                    format!("`{}` already handles `{}`", sig.name, hs.event),
                                )
                                .label(first.event_range, "handled here first")
                                .help("put both in one handler; the most specific handler runs, so a second one for the same filter would never run"),
                            );
                            continue;
                        }
                        sig.handlers.push(hs);
                    }
                }
            }
        }
        if let Some(first) = out.components.iter().find(|c| c.name == sig.name) {
            out.diagnostics.push(
                Diagnostic::error(
                    "P0404",
                    sig.name_range,
                    format!("`{}` is declared twice", sig.name),
                )
                .label(first.name_range, "first declared here"),
            );
            continue;
        }
        out.components.push(sig);
    }
    // Error nodes at the item level were reported by the parser.
    let _ = SyntaxKind::Error;
    out
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

fn var_sig(v: ast::VarMember<'_>, diags: &mut Vec<Diagnostic>) -> Option<VarSig> {
    let name = v.name()?;
    if is_capitalized(&name.text) {
        diags.push(
            Diagnostic::error(
                "P0405",
                name.range,
                format!(
                    "values and fields start with a small letter: `{}`",
                    name.text
                ),
            )
            .fix(
                format!("rename it `{}`", name.text.to_ascii_lowercase()),
                name.range,
                name.text.to_ascii_lowercase(),
            ),
        );
    }
    let audience = match v.sync() {
        None => Audience::Server,
        Some(s) => match s.audience.as_deref() {
            None => Audience::Public,
            Some("owner") => Audience::Owner,
            Some(other) => {
                diags.push(
                    Diagnostic::error(
                        "P0406",
                        s.range,
                        format!("`sync({other})` isn't supported by this compiler yet"),
                    )
                    .help("use `sync` (everyone who can see it) or `sync(owner)`"),
                );
                Audience::Public
            }
        },
    };
    let declared = v.ty().and_then(|t| {
        let tn = t.name()?;
        match Ty::from_name(&tn.text) {
            Some(ty) if matches!(ty, Ty::Int | Ty::Bool | Ty::Str | Ty::Text) => {
                Some((ty, tn.range))
            }
            Some(ty) => {
                diags.push(Diagnostic::error(
                    "P0407",
                    tn.range,
                    format!("a component var can't be {} in this compiler yet", ty.a()),
                ));
                None
            }
            None => {
                diags.push(Diagnostic::error(
                    "P0201",
                    tn.range,
                    format!("there is no type `{}`", tn.text),
                ));
                None
            }
        }
    });
    let init = v.init().and_then(|e| const_value(e, diags));
    let (ty, init) = match (declared, init) {
        (Some((ty, _)), Some((value, vty, range))) => {
            let vty = if vty == Ty::Str && ty == Ty::Text {
                Ty::Text
            } else {
                vty
            };
            if vty != ty {
                diags.push(Diagnostic::error(
                    "P0301",
                    range,
                    format!(
                        "`{}` is {}, but its starting value is {}",
                        name.text,
                        ty.a(),
                        vty.a()
                    ),
                ));
            }
            (ty, value)
        }
        (Some((ty, _)), None) => (ty, default_of(ty)),
        (None, Some((value, vty, _))) => (vty, value),
        (None, None) => {
            if v.init().is_none() {
                diags.push(
                    Diagnostic::error(
                        "P0408",
                        name.range,
                        format!("`{}` needs a type or a starting value", name.text),
                    )
                    .help("types are inferred from starting values: `var clicks = 0`"),
                );
            }
            return None;
        }
    };
    Some(VarSig {
        name: name.text.clone(),
        name_range: name.range,
        ty,
        audience,
        init,
    })
}

fn default_of(ty: Ty) -> Const {
    match ty {
        Ty::Bool => Const::Bool(false),
        Ty::Str | Ty::Text => Const::Str(String::new()),
        _ => Const::Int(0),
    }
}

/// A starting value: a literal, possibly negated.
fn const_value(e: ast::Expr<'_>, diags: &mut Vec<Diagnostic>) -> Option<(Const, Ty, TextRange)> {
    match e.kind() {
        ExprKind::Literal(t) => literal(t, diags).map(|(c, ty)| (c, ty, t.range)),
        ExprKind::Prefix {
            op,
            operand: Some(inner),
        } if op.text == "-" => match const_value(inner, diags)? {
            (Const::Int(n), Ty::Int, _) => Some((Const::Int(-n), Ty::Int, e.range())),
            _ => None,
        },
        _ => {
            diags.push(
                Diagnostic::error(
                    "P0409",
                    e.range(),
                    "a starting value must be a literal in this compiler",
                )
                .help("write the value itself, such as `0`, `true` or `\"\"`"),
            );
            None
        }
    }
}

/// A literal token's value and type.
pub fn literal(t: &patina_syntax::SyntaxToken, diags: &mut Vec<Diagnostic>) -> Option<(Const, Ty)> {
    match t.kind {
        SyntaxKind::Int => {
            let digits: String = t.text.chars().filter(|c| *c != '_').collect();
            match digits.parse::<i64>() {
                Ok(n) => Some((Const::Int(n), Ty::Int)),
                Err(_) => {
                    diags.push(Diagnostic::error(
                        "P0302",
                        t.range,
                        format!("`{}` is too big for an int", t.text),
                    ));
                    None
                }
            }
        }
        SyntaxKind::Str => Some((Const::Str(ast::string_value(t)), Ty::Str)),
        SyntaxKind::Ident if t.text == "true" => Some((Const::Bool(true), Ty::Bool)),
        SyntaxKind::Ident if t.text == "false" => Some((Const::Bool(false), Ty::Bool)),
        SyntaxKind::Float | SyntaxKind::Quantity => {
            diags.push(Diagnostic::error(
                "P0902",
                t.range,
                format!(
                    "`{}`: floats and units aren't supported by this compiler yet",
                    t.text
                ),
            ));
            None
        }
        _ => None,
    }
}

fn handler_sig(
    component: &str,
    h: ast::Handler<'_>,
    member_index: usize,
    prelude: &Prelude,
    vars: &[VarSig],
    diags: &mut Vec<Diagnostic>,
) -> Option<HandlerSig> {
    let words = h.event();
    let event_name: Vec<&str> = words.iter().map(|t| t.text.as_str()).collect();
    let event_name = event_name.join(".");
    let range = h.event_range();
    let Some(event) = prelude.event(&event_name) else {
        let known: Vec<&str> = prelude.events.iter().map(|e| e.name.as_str()).collect();
        let mut d = Diagnostic::error("P0501", range, format!("there is no event `{event_name}`"));
        if let Some(close) = closest(&event_name, known.iter().copied()) {
            d = d.help(format!("did you mean `{close}`?")).fix(
                format!("change it to `{close}`"),
                range,
                close,
            );
        } else {
            d = d.help(format!("events a component hears: {}", known.join(", ")));
        }
        diags.push(d);
        return None;
    };
    let mut params = Vec::new();
    for (i, p) in h.params().enumerate() {
        let Some(pname) = p.name() else { continue };
        let Some(ep) = event.params.get(i) else {
            diags.push(Diagnostic::error(
                "P0502",
                p.range(),
                format!(
                    "`{event_name}` gives {} value(s); there is nothing for `{}`",
                    event.params.len(),
                    pname.text
                ),
            ));
            continue;
        };
        if let Some(v) = vars.iter().find(|v| v.name == pname.text) {
            diags.push(
                Diagnostic::error(
                    "P0202",
                    pname.range,
                    format!("`{}` is already a member of `{component}`", pname.text),
                )
                .label(v.name_range, "the member")
                .help("members are used by their bare name, so a parameter can't reuse one: rename the parameter"),
            );
        }
        let base = Ty::from_surface(ep.ty);
        let (ty, filter) = match p.ty().and_then(|t| t.name()) {
            None => (base, None),
            Some(tn) => match Ty::from_name(&tn.text) {
                Some(t) if t == base => (base, None),
                Some(t) if ep.filters.iter().any(|f| Ty::from_surface(*f) == t) => (t, Some(t)),
                Some(t) => {
                    diags.push(Diagnostic::error(
                        "P0503",
                        tn.range,
                        format!(
                            "`{event_name}`'s {} is {}, so it can't be {}",
                            ep.name,
                            base.a(),
                            t.a()
                        ),
                    ));
                    (Ty::Error, None)
                }
                None => {
                    diags.push(Diagnostic::error(
                        "P0201",
                        tn.range,
                        format!("there is no type `{}`", tn.text),
                    ));
                    (Ty::Error, None)
                }
            },
        };
        params.push(HandlerParam {
            name: pname.text.clone(),
            name_range: pname.range,
            ty,
            filter,
        });
    }
    Some(HandlerSig {
        event: event_name.clone(),
        event_id: event.id,
        event_range: range,
        params,
        qualified: format!("{component}.{event_name}"),
        member_index,
    })
}

/// The candidate nearest `word` by edit distance, if it is near enough to be a typo.
pub fn closest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        let d = distance(word, c);
        if d <= 2.max(word.len() / 3) && best.is_none_or(|(b, _)| d < b) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}

fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (row[j] + 1)
                .min(row[j - 1] + 1)
                .min(prev + usize::from(a[i - 1] != b[j - 1]));
            prev = cur;
        }
    }
    row[b.len()]
}
