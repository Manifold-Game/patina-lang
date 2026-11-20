//! Blocks [B1, B2]: what the checker knows of a block's definition.
//!
//! A block type's state lives in its definition, not in its script: the
//! `properties` of its data file, where its collision (and, once the engine has
//! them, its models and light) already switch on them. A script reads and changes
//! them as `block.stage`, typed from the definition. Its settings' values are the
//! definition's too (`settings: { … }`), checked against the script's
//! declarations.
//!
//! The host's backend reads the files (`patina_manifold::block_defs`): this holds
//! only what it found, so the checker needs no file format. Of a definition the
//! checker reads four fields, `name`, `properties`, `settings` and `traits`; the
//! engine is the authority on everything else in the file.

use patina_syntax::ast::{self, ExprKind};
use patina_syntax::{SyntaxKind, SyntaxToken, TextRange};

use crate::diag::{Diagnostic, Edit};
use crate::items::{BlockSig, ComponentSig, ItemCx};

/// Where a mod lists its blocks, as messages name it.
pub const DECLARED: &str = "data/declarations/blocks.ron";

/// The property names the engine keeps for a block's own state, which it refuses
/// in a definition at boot: the engine's `RESERVED_NAMES`
/// (`manifold-block-model/src/props.rs`), checked against it by
/// `e2e/manifold/tests/engine_limits.rs`.
pub const RESERVED_NAMES: &[&str] = &[
    "o",
    "lock",
    "facing",
    "axis",
    "half",
    "rotation",
    "north",
    "east",
    "south",
    "west",
    "up",
    "down",
    "shape",
    "connections",
    "waterlogged",
];

/// What the checker makes of `block Name { … }`'s header: the definition it is
/// typed from, matched by the key's name (`Nightbloom` is `…:nightbloom`).
pub fn block_sig(
    b: ast::BlockItem<'_>,
    name: &SyntaxToken,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> BlockSig {
    let keyword = b.keyword().map_or(b.range(), |t| t.range);
    if let Some(m) = b.modifier() {
        diags.push(
            Diagnostic::error(
                "P0452",
                m.range,
                if m.text == "client" {
                    "a block's code is the server's: `client` is for components".to_string()
                } else {
                    format!(
                        "`{}` can't stand before `block`: other mods reach a block through the traits it offers",
                        m.text
                    )
                },
            )
            .fix(format!("Remove `{}`", m.text), m.range, ""),
        );
    }
    let local = crate::predict::snake(&name.text);
    let found: Vec<&BlockDef> = cx
        .assets
        .blocks()
        .filter(|d| d.local_name() == local)
        .collect();
    let def = match found.as_slice() {
        [] => {
            diags.push(
                Diagnostic::error(
                    "P0453",
                    name.range,
                    format!("there is no block `{local}` in this mod's definitions ({DECLARED})"),
                )
                .help(format!(
                    "a block's script is typed from its definition: list the block's file in `{DECLARED}`"
                )),
            );
            None
        }
        [one] => Some((*one).clone()),
        [first, second, ..] => {
            diags.push(Diagnostic::error(
                "P0454",
                name.range,
                format!(
                    "two definitions are blocks named `{local}`: `{}` in {} and `{}` in {}",
                    first.key, first.file, second.key, second.file
                ),
            ));
            Some((*first).clone())
        }
    };
    BlockSig { def, keyword }
}

/// `var` in a block [B2]: its state belongs in its definition. The help says
/// what to add, and the fix adds it there and takes the `var` out.
pub fn var_in_block(v: ast::VarMember<'_>, sig: &ComponentSig, src: &str) -> Diagnostic {
    let at = v.syntax().token_text("var").map_or(v.range(), |t| t.range);
    let mut d = Diagnostic::error(
        "P0455",
        at,
        "Blocks keep their state in their definition, not in the script.",
    );
    let Some(name) = v.name() else { return d };
    let def = sig.block.as_ref().and_then(|b| b.def.as_ref());
    let file = def.map_or("the block's definition", BlockDef::file_name);
    // What the var holds, as a property: a bool, or a whole number from 0.
    let init = v.init().and_then(|e| match e.kind() {
        ExprKind::Literal(t) if t.text == "true" || t.text == "false" => Some((
            "bool".to_string(),
            format!("(name: \"{}\", kind: Bool, default: {})", name.text, t.text),
        )),
        ExprKind::Literal(t) if t.kind == SyntaxKind::Int => {
            let n: i64 = t.text.replace('_', "").parse().ok()?;
            let max = n.max(1);
            Some((
                format!("0..{max}"),
                format!(
                    "(name: \"{}\", kind: Int(min: 0, max: {max}), default: {n})",
                    name.text
                ),
            ))
        }
        _ => None,
    });
    let Some((kind, entry)) = init else {
        return d.help(
            "a block's properties are whole numbers in a range, bools and names (enums): keep text, floats and references in a component",
        );
    };
    // A name the engine keeps can't be a property (P0477): no fix writes one.
    if RESERVED_NAMES.contains(&name.text.as_str()) {
        return d.help(format!(
            "Add it to the properties in {file} under another name: the engine keeps `{}` for a block's orientation or connections.",
            name.text
        ));
    }
    d = d.help(format!(
        "Add `{}: {kind}` to the properties in {file}, then use `block.{}`.",
        name.text, name.text
    ));
    let Some((def, add_at)) = def.and_then(|d| d.add_at.map(|a| (d, a))) else {
        return d;
    };
    let comma = if def.needs_comma { "," } else { "" };
    let insert = if def.has_properties {
        format!("{comma}\n        {entry},")
    } else {
        format!("{comma}\n    properties: [\n        {entry},\n    ],\n")
    };
    // The `var`'s whole line goes from the script.
    let r = v.range();
    let start = src[..r.start as usize].rfind('\n').map_or(0, |i| i + 1);
    let end = src[r.end as usize..]
        .find('\n')
        .map_or(src.len(), |i| r.end as usize + i + 1);
    d.fix_edits(
        "Add it to the definition",
        vec![
            Edit {
                range: TextRange::new(add_at, add_at),
                insert,
                file: Some(def.file.clone()),
            },
            Edit {
                range: TextRange::new(start as u32, end as u32),
                insert: String::new(),
                file: None,
            },
        ],
    )
}

/// One block type's definition, as the checker needs it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockDef {
    /// The block type's key: `game:nightbloom`.
    pub key: String,
    /// The definition's file, as the mod names it (`assets/blocks/nightbloom.ron`).
    pub file: String,
    /// Where the key is written in the file.
    pub key_range: TextRange,
    pub properties: Vec<PropDef>,
    /// Where a new property is written: just inside the `properties` list's closing
    /// bracket, or, with no list, just inside the definition's closing parenthesis.
    pub add_at: Option<u32>,
    /// Whether the file has a `properties` list (a new property goes in it) or not
    /// (a new list is written).
    pub has_properties: bool,
    /// Whether what stands before [`Self::add_at`] needs a `,` before something new.
    pub needs_comma: bool,
    /// The values its `settings: { … }` gives the script's settings.
    pub settings: Vec<SettingValue>,
    /// The traits it gives the type, by key (`manifold:usable`).
    pub traits: Vec<String>,
}

impl BlockDef {
    /// The part of the key after its namespace: `nightbloom`.
    pub fn local_name(&self) -> &str {
        self.key.split_once(':').map_or(&self.key, |(_, n)| n)
    }

    /// The namespace of the key: `game`.
    pub fn namespace(&self) -> &str {
        self.key.split_once(':').map_or("", |(ns, _)| ns)
    }

    pub fn prop(&self, name: &str) -> Option<(usize, &PropDef)> {
        self.properties
            .iter()
            .enumerate()
            .find(|(_, p)| p.name == name)
    }

    /// The file's name alone: `nightbloom.block.ron`, as messages name it.
    pub fn file_name(&self) -> &str {
        self.file.rsplit('/').next().unwrap_or(&self.file)
    }
}

/// One stored property: `(name: "stage", kind: Int(min: 0, max: 4), default: 0)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PropDef {
    pub name: String,
    pub kind: PropKind,
    /// Its default as written: `0`, `false`, `"red"`.
    pub default: String,
    /// Where its entry is written in the file.
    pub range: TextRange,
}

/// A property's kind, as the engine's definitions declare it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropKind {
    Bool,
    /// Whole numbers from `min` to `max`, both ends included.
    Int {
        min: i64,
        max: i64,
    },
    /// The listed names, in order.
    Enum(Vec<String>),
}

impl PropKind {
    /// How a message names it: `0..4`, `bool`, `red, green`.
    pub fn words(&self) -> String {
        match self {
            PropKind::Bool => "bool".into(),
            PropKind::Int { min, max } => format!("{min}..{max}"),
            PropKind::Enum(cases) => cases.join(", "),
        }
    }
}

/// A value a definition gives one of its script's settings: `"grow_time": 480.0`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SettingValue {
    pub name: String,
    /// The value as written (RON text): `480.0`, `"game:night_petal"`, `true`.
    pub value: String,
    pub name_range: TextRange,
    pub value_range: TextRange,
}

/// What is said of a block once its members are read: its `catch_up`'s count, its
/// `use` and its definition's settings [B1, B5].
pub fn check_block(sig: &ComponentSig, diags: &mut Vec<Diagnostic>) {
    let Some(b) = &sig.block else { return };
    // `missed` counts the runs of the block's own timer: with none it misses
    // nothing, and with several this compiler can't say which.
    let timers = sig.handlers.iter().filter(|h| h.every.is_some()).count();
    for h in sig.handlers.iter().filter(|h| h.event == "catch_up") {
        let Some(missed) = h.params.first() else {
            continue;
        };
        if timers == 0 {
            diags.push(Diagnostic::error(
                "P0459",
                missed.name_range,
                format!(
                    "`{}` has no `on every`, so `{}` would always be 0",
                    sig.name, missed.name
                ),
            ));
        } else if timers > 1 {
            diags.push(Diagnostic::error(
                "P0459",
                missed.name_range,
                format!(
                    "`{}` has {timers} timers, and `{}` counts one: which one isn't built in this compiler yet",
                    sig.name, missed.name
                ),
            ));
        }
    }
    let Some(def) = &b.def else { return };
    // A name the engine keeps for a block's orientation or connections: it would
    // refuse the whole type at boot.
    for p in def
        .properties
        .iter()
        .filter(|p| RESERVED_NAMES.contains(&p.name.as_str()))
    {
        diags.push(
            Diagnostic::error(
                "P0477",
                p.range,
                format!(
                    "`{}` is a name the engine keeps for a block's orientation or connections, so a property can't take it",
                    p.name
                ),
            )
            .help("give the property a name of its own")
            .in_file(&def.file),
        );
    }
    // A use reaches a block's script only when the type is usable, which is the
    // definition's to say (content).
    if let Some(h) = sig.handlers.iter().find(|h| h.event == "use")
        && !def.traits.iter().any(|t| t == "manifold:usable")
    {
        diags.push(
            Diagnostic::warning(
                "P0460",
                h.event_range,
                "`on use` runs only for a block whose definition gives it `manifold:usable` in `traits`",
            )
            .help(format!(
                "add `traits: {{ \"manifold:usable\": true }}` to {}",
                def.file_name()
            )),
        );
    }
    // The values the definition gives the script's settings [B1].
    for v in &def.settings {
        match sig.setting(&v.name) {
            None => diags.push(
                Diagnostic::error(
                    "P0461",
                    v.name_range,
                    format!("`{}` is not a setting of `{}`", v.name, sig.name),
                )
                .in_file(&def.file),
            ),
            Some((_, s)) if !fits(&v.value, s.ty) => diags.push(
                Diagnostic::error(
                    "P0462",
                    v.value_range,
                    format!(
                        "`{}` is {} in `{}`'s script, and `{}` is not one",
                        v.name,
                        s.ty.a(),
                        sig.name,
                        v.value
                    ),
                )
                .in_file(&def.file),
            ),
            Some(_) => {}
        }
    }
}

/// Whether a definition's value (RON text) can be a setting of type `ty`: a whole
/// number for an `int`, a number for any quantity, `true` or `false`, a string for
/// text or a key. Anything this cannot tell is left to the engine.
fn fits(value: &str, ty: crate::ty::Ty) -> bool {
    use crate::ty::Ty;
    let v = value.trim();
    let number = v.trim_start_matches('-').replace('_', "");
    let is_int = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
    let is_number = is_int || number.parse::<f64>().is_ok();
    let is_string = v.starts_with('"');
    match ty {
        Ty::Int => is_int,
        Ty::Float | Ty::Time | Ty::Angle | Ty::Distance | Ty::Speed | Ty::Rate => is_number,
        Ty::Bool => v == "true" || v == "false",
        Ty::Str | Ty::Text => is_string,
        Ty::Host(_) => is_string || !is_number,
        _ => true,
    }
}

/// How a block's `on every` runs, worked out from the numbers and settings it is
/// written with [B4]: the engine is told it when the mod loads. `None` when this
/// compiler can't work it out (a count of ticks, whose length is the world's to
/// say, is one).
pub fn timer_form(h: ast::Handler<'_>, sig: &ComponentSig) -> Option<crate::items::BlockTimer> {
    use crate::items::BlockTimer;
    let written = h.interval()?;
    let bits = |x: f64| (x.is_finite() && x > 0.0).then(|| x.to_bits());
    if let ExprKind::Binary {
        lhs: Some(a),
        op,
        rhs: Some(b),
    } = written.kind()
        && op.text == ".."
        && h.every_random().is_none()
        && h.chance().is_none()
    {
        let (lo, hi) = (number(a, sig)?, number(b, sig)?);
        return (lo <= hi).then_some(BlockTimer::Range(bits(lo)?, bits(hi)?));
    }
    let every = bits(number(written, sig)?)?;
    if h.every_random().is_some() {
        return Some(BlockTimer::Memoryless(every));
    }
    if let Some(c) = h.chance() {
        let chance = number(c, sig)?;
        return (0.0..=1.0).contains(&chance).then_some(BlockTimer::Chance {
            step: every,
            chance: chance.to_bits(),
        });
    }
    Some(BlockTimer::Exact(every))
}

/// Why [`timer_form`] could not work out a block's timer, said where the item is read
/// [B4], each at its part: a name that is no setting of the block (P0471), an interval
/// that isn't worked out from numbers and settings (P0475, at `at`), a chance that is
/// no number from 0 to 1 (P0470). Else P0475.
pub fn timer_refused(h: ast::Handler<'_>, sig: &ComponentSig, at: TextRange) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if let Some(x) = h.interval() {
        let ranged = match x.kind() {
            ExprKind::Binary {
                lhs: Some(a),
                op,
                rhs: Some(b),
            } if op.text == ".." && h.every_random().is_none() && h.chance().is_none() => {
                number(a, sig).is_some() && number(b, sig).is_some()
            }
            _ => number(x, sig).is_some(),
        };
        if let Some(d) = not_setting(x, sig, "how often it runs") {
            out.push(d);
        } else if !ranged {
            out.push(how_often_unknown(at));
        }
    }
    if let Some(c) = h.chance() {
        if let Some(d) = not_setting(c, sig, "its chance") {
            out.push(d);
        } else if number(c, sig).is_none_or(|x| !(0.0..=1.0).contains(&x)) {
            out.push(Diagnostic::error(
                "P0470",
                c.range(),
                "a chance is a number from 0 to 1: `chance: 0.05` is one roll in twenty",
            ));
        }
    }
    if out.is_empty() {
        out.push(how_often_unknown(at));
    }
    out
}

/// P0471: the first name in `x` that is no setting of the block.
fn not_setting(x: ast::Expr<'_>, sig: &ComponentSig, what: &str) -> Option<Diagnostic> {
    let bad =
        x.0.descendant_tokens()
            .iter()
            .find(|t| t.kind == SyntaxKind::Ident && sig.setting(&t.text).is_none())
            .map(|t| t.range)?;
    Some(Diagnostic::error(
        "P0471",
        bad,
        format!(
            "a block's timer is set when the mod loads: {what} may use only the block's settings and numbers"
        ),
    ))
}

fn how_often_unknown(at: TextRange) -> Diagnostic {
    Diagnostic::error(
        "P0475",
        at,
        "this compiler could not work out how often this block's timer runs: write it in seconds or minutes, with numbers and the block's settings (how long a tick is, is the world's to say)",
    )
}

/// A number, a quantity in seconds, a setting's value (its definition's, else its
/// default) or arithmetic of them.
pub(crate) fn number(e: ast::Expr<'_>, sig: &ComponentSig) -> Option<f64> {
    match e.kind() {
        ExprKind::Literal(t) => match t.kind {
            // A count of ticks: how long one is is the world's to say.
            SyntaxKind::Quantity if t.text.ends_with('t') => None,
            SyntaxKind::Quantity => crate::items::quantity(&t.text).map(|(v, _)| v),
            SyntaxKind::Int | SyntaxKind::Float => t.text.replace('_', "").parse().ok(),
            _ => None,
        },
        ExprKind::Name(t) => setting_value(sig, &t.text),
        ExprKind::Paren(Some(x)) => number(x, sig),
        ExprKind::Binary {
            lhs: Some(a),
            op,
            rhs: Some(b),
        } => {
            let (x, y) = (number(a, sig)?, number(b, sig)?);
            match op.text.as_str() {
                "+" => Some(x + y),
                "-" => Some(x - y),
                "*" => Some(x * y),
                "/" if y != 0.0 => Some(x / y),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A setting's value: what the block's definition gives it, else its default.
fn setting_value(sig: &ComponentSig, name: &str) -> Option<f64> {
    let (_, s) = sig.setting(name)?;
    let given = sig
        .block
        .as_ref()
        .and_then(|b| b.def.as_ref())
        .and_then(|d| d.settings.iter().find(|v| v.name == name));
    if let Some(v) = given {
        return v.value.trim().replace('_', "").parse().ok();
    }
    match s.init {
        crate::items::Const::Float(bits) => Some(f64::from_bits(bits)),
        crate::items::Const::Int(n) => Some(n as f64),
        _ => None,
    }
}
