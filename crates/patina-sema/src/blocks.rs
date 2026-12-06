//! Blocks [B1, B2]: what the checker knows of a block's definition.
//!
//! A block type's state lives in its definition, not in its script: the
//! `properties` of its data file, where its collision, looks, light and loot
//! switch on them (`states: [(when: (props: {…}), …)]` and a model's parts' `when`,
//! blocks E6). A script reads and changes them as `block.stage`, typed from the
//! definition. Its settings' values are the definition's too (`settings: { … }`),
//! checked against the script's declarations.
//!
//! The host's backend reads the files (`patina_manifold::block_defs`): this holds
//! only what it found, so the checker needs no file format. Of a definition the
//! checker reads `name`, `properties`, `settings`, `traits`, and the `when`s and
//! loot tables of its states and its model's parts; the engine is the authority on
//! everything else in the file.

use patina_syntax::ast::{self, ExprKind};
use patina_syntax::{SyntaxKind, SyntaxToken, TextRange};

use crate::diag::{Diagnostic, Edit};
use crate::items::{BlockSig, ComponentSig, ItemCx};
use crate::surface::Words;
use patina_host::surface::{SideRole, TriggerOptionClass};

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
    b: ast::KindItem<'_>,
    name: &SyntaxToken,
    cx: &ItemCx<'_>,
    diags: &mut Vec<Diagnostic>,
) -> BlockSig {
    let keyword = b.word().map_or(b.range(), |t| t.range);
    let words = cx.words();
    // `pub block Conveyor`: other mods can name it [X5]. A side can't stand there:
    // a block's code is the authority's. (A word the host doesn't know is said
    // where every modifier is checked, `surface::check`.)
    let known = b
        .modifiers()
        .filter_map(|m| m.word())
        .find(|w| words.0.modifier(&w.text).is_some());
    if let Some(m) = known {
        let local = words.side(b.modifiers(), SideRole::Local).is_some();
        let kind = b.word().map_or("block", |w| w.text.as_str());
        diags.push(
            Diagnostic::error(
                "P0452",
                m.range,
                if local {
                    format!(
                        "a {kind}'s code is the server's: `{}` is for components",
                        m.text
                    )
                } else {
                    format!("`{}` can't stand before `{kind}`", m.text)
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
    let key = def.as_ref().map(|d| d.key.clone());
    BlockSig { def, key, keyword }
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
    /// Its per-state overrides, `states: [(when: (props: {…}), …)]`, in order
    /// [B2; blocks E6].
    pub states: Vec<StateDef>,
    /// The `when` of each element of its model, and of each state's model, that has
    /// one: parts drawn only on some values [blocks E6.1].
    pub parts: Vec<When>,
}

/// The values a state or a model's part applies to: `when: (props: {"stage": "4"})`
/// [blocks E6].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct When {
    /// Each property it names, with its value, in the order written.
    pub props: Vec<WhenProp>,
    /// Where the `when` is written: its name, to its value's closing bracket.
    pub range: TextRange,
}

/// One `"stage": "4"` of a [`When`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WhenProp {
    pub name: String,
    pub name_range: TextRange,
    /// The value as text (a string's, without its quotes), or `None` when it is
    /// written as something other than a string.
    pub value: Option<String>,
    /// The value as written (a number's digits), and where.
    pub written: String,
    pub value_range: TextRange,
}

/// One of a definition's `states`: what applies to the values its `when` names
/// [blocks E6]. Only what the hover says and the checker reads is kept; the
/// engine reads the rest.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StateDef {
    pub when: When,
    /// `light_level: Some(7)`, as written.
    pub light_level: Option<String>,
    /// `light_color: Some("#9DB8FF")`.
    pub light_color: Option<String>,
    /// Whether it gives those values a whole model of their own (`shape: Some(…)`).
    pub shape: bool,
    /// Whether it gives those values textures of their own (`textures: Some(…)`).
    pub textures: bool,
    /// The loot table a break of those values rolls (`loot: Some("game:ripe")`), and
    /// where its key is written.
    pub loot: Option<(String, TextRange)>,
}

impl When {
    /// How a message or a hover names the values: `stage 4, lit true`.
    pub fn words(&self) -> String {
        self.props
            .iter()
            .map(|p| format!("{} {}", p.name, p.value.as_deref().unwrap_or(&p.written)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Whether it names property `name`.
    pub fn names(&self, name: &str) -> bool {
        self.props.iter().any(|p| p.name == name)
    }
}

impl StateDef {
    /// What it changes, as a hover says it: `light 7 #9DB8FF, its own model, loot
    /// game:ripe`.
    pub fn changes(&self) -> String {
        let mut out = Vec::new();
        match (&self.light_level, &self.light_color) {
            (Some(l), Some(c)) => out.push(format!("light {l} `{c}`")),
            (Some(l), None) => out.push(format!("light {l}")),
            (None, Some(c)) => out.push(format!("light `{c}`")),
            (None, None) => {}
        }
        if self.shape {
            out.push("its own model".into());
        }
        if self.textures {
            out.push("its own textures".into());
        }
        if let Some((t, _)) = &self.loot {
            out.push(format!("loot `{t}`"));
        }
        if out.is_empty() {
            "nothing the compiler reads".into()
        } else {
            out.join(", ")
        }
    }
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

    /// The values it takes, as a sentence ends with them: `a whole number from 0 to
    /// 4`, `true or false`, `one of "red", "green"`.
    pub fn values(&self) -> String {
        match self {
            PropKind::Bool => "`true` or `false`".into(),
            PropKind::Int { min, max } => format!("a whole number from {min} to {max}"),
            PropKind::Enum(cases) => {
                let quoted: Vec<String> = cases.iter().map(|c| format!("`{c}`")).collect();
                format!("one of {}", quoted.join(", "))
            }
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

/// What is said of a block's or a component's `on catch_up` once its members are
/// read: `missed` counts the runs of its own timer, so it needs exactly one [B5].
pub fn check_catch_up(sig: &ComponentSig, diags: &mut Vec<Diagnostic>) {
    // With no timer it misses nothing, and with several this compiler can't say
    // which.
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
}

/// The trait a block's definition names its container's layout with [B3].
pub const CONTAINER_LAYOUT: &str = "manifold:container_layout";

/// What is said of a block's `needs` of the container its cell hosts
/// (`needs storage: Inventory`) [B3; the owner's decision, 2026-12-04]: its
/// definition names the layout, which says its slots.
pub fn container_need(c: &ComponentSig, n: &crate::items::NeedSig) -> Option<Diagnostic> {
    let def = c.block.as_ref()?.def.as_ref()?;
    if def.traits.iter().any(|t| t == CONTAINER_LAYOUT) {
        return None;
    }
    Some(
        Diagnostic::error(
            "P0629",
            n.component_range,
            format!(
                "`{}` names the container the block's cell holds, and the block's definition names no layout for it",
                n.component
            ),
        )
        .help(format!(
            "add `\"{CONTAINER_LAYOUT}\": \"base:chest\"` (or a layout of your own) to `traits` in {}",
            def.file_name()
        )),
    )
}

/// What is said of a block once its members are read: its `use` and its
/// definition's settings [B1]. Its `catch_up`'s count is [`check_catch_up`]'s.
pub fn check_block(sig: &ComponentSig, diags: &mut Vec<Diagnostic>) {
    let Some(b) = &sig.block else { return };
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

/// What a block's definition says per state, checked where a script is typed from
/// it [B2; blocks E6]: each `when`, of a state or of a part of its model, names
/// properties of the definition and values they take (P0625), and each state's
/// loot table is one the mod or its dependencies declare (P0615). The rest of a
/// state (its light, model, textures) is the engine's to check, at load.
pub fn check_states(
    sig: &ComponentSig,
    assets: &crate::items::Assets,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(def) = sig.block.as_ref().and_then(|b| b.def.as_ref()) else {
        return;
    };
    for s in &def.states {
        check_when(def, &s.when, true, diags);
        let Some((key, at)) = &s.loot else { continue };
        if assets.has(key, "loot_table") {
            continue;
        }
        let near =
            crate::items::closest(key, assets.keys().filter(|k| assets.has(k, "loot_table")));
        let mut d = Diagnostic::error("P0615", *at, format!("there is no loot_table `{key}`"))
            .in_file(&def.file);
        d = match near {
            Some(c) => d
                .help(format!("did you mean `{c}`?"))
                .fix(format!("Use `{c}`"), *at, c.to_string()),
            None => d.help(
                "a state's `loot` names a loot table the mod or its dependencies declare (`data/loot_tables/`)",
            ),
        };
        diags.push(d);
    }
    for w in &def.parts {
        check_when(def, w, false, diags);
    }
}

/// P0625: what is wrong with `w` against `def`'s properties, said at each part of
/// it. `state` says whether it is a state's (or a part's of a model).
fn check_when(def: &BlockDef, w: &When, state: bool, diags: &mut Vec<Diagnostic>) {
    if w.props.is_empty() {
        let said = if state {
            "this state names no property, so it would apply to every value: give the type itself what every value takes"
        } else {
            "this part's `when` names no property: a part drawn on every value needs no `when`"
        };
        diags.push(
            Diagnostic::error("P0625", w.range, said)
                .help("name a property and a value: `when: (props: {\"stage\": \"4\"})`")
                .in_file(&def.file),
        );
        return;
    }
    for p in &w.props {
        let Some((_, prop)) = def.prop(&p.name) else {
            let names: Vec<String> = def
                .properties
                .iter()
                .map(|q| format!("`{}`", q.name))
                .collect();
            let has = if names.is_empty() {
                "it declares none".to_string()
            } else {
                format!("its properties are {}", names.join(", "))
            };
            let mut d = Diagnostic::error(
                "P0625",
                p.name_range,
                format!("`{}` is not a property of `{}`: {has}", p.name, def.key),
            )
            .in_file(&def.file);
            if let Some(c) =
                crate::items::closest(&p.name, def.properties.iter().map(|q| q.name.as_str()))
            {
                d = d.help(format!("did you mean `{c}`?")).fix(
                    format!("Use `{c}`"),
                    p.name_range,
                    c.to_string(),
                );
            }
            diags.push(d);
            continue;
        };
        match &p.value {
            // `"stage": 4`: the engine reads each value as a string.
            None => diags.push(
                Diagnostic::error(
                    "P0625",
                    p.value_range,
                    format!(
                        "a `when` writes each value as a string: `\"{}\"`, not `{}`",
                        p.written, p.written
                    ),
                )
                .fix(
                    "Write it as a string",
                    p.value_range,
                    format!("\"{}\"", p.written),
                )
                .in_file(&def.file),
            ),
            Some(v) if !takes(&prop.kind, v) => diags.push(
                Diagnostic::error(
                    "P0625",
                    p.value_range,
                    format!(
                        "`{v}` is not a value of `{}`, which is {}",
                        p.name,
                        prop.kind.values()
                    ),
                )
                .in_file(&def.file),
            ),
            Some(_) => {}
        }
    }
}

/// Whether a property of kind `kind` takes the value `v`, as a `when` writes it.
fn takes(kind: &PropKind, v: &str) -> bool {
    match kind {
        PropKind::Bool => v == "true" || v == "false",
        PropKind::Int { min, max } => v.parse::<i64>().is_ok_and(|n| (*min..=*max).contains(&n)),
        PropKind::Enum(cases) => cases.iter().any(|c| c == v),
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
        Ty::Float
        | Ty::Time
        | Ty::Angle
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => is_number,
        Ty::Bool => v == "true" || v == "false",
        Ty::Str | Ty::Text => is_string,
        Ty::Host(_) => is_string || !is_number,
        _ => true,
    }
}

/// How a block's `on every` runs, worked out from the numbers and settings it is
/// written with [B4]: the engine is told it when the mod loads. An interval in
/// ticks (`20t`) is the engine's count of ticks, and one that is a setting times
/// or over a number (`grow_time / 2`, `stages * 20t`) follows the setting when it
/// changes [blocks-1b]. `None` when this compiler can't work it out.
pub fn timer_form(
    h: ast::Handler<'_>,
    words: Words<'_>,
    sig: &ComponentSig,
) -> Option<crate::items::BlockTimer> {
    use crate::items::BlockTimer;
    let written = h.interval()?;
    if let ExprKind::Binary {
        lhs: Some(a),
        op,
        rhs: Some(b),
    } = written.kind()
        && op.text == ".."
        && h.every_random().is_none()
        && words.chance(h).is_none()
    {
        let (lo, hi) = (interval(a, sig)?, interval(b, sig)?);
        // Both the same count, or the engine's seconds and ticks apart: only a
        // range of one count can be checked to run from low to high.
        if lo.1 == hi.1 && lo.0 > hi.0 {
            return None;
        }
        return Some(BlockTimer::Range(lo.2, hi.2));
    }
    let every = interval(written, sig)?.2;
    if h.every_random().is_some() {
        return Some(BlockTimer::Memoryless(every));
    }
    if let Some(c) = words.chance(h) {
        let chance = number(c, sig)?;
        return (0.0..=1.0).contains(&chance).then_some(BlockTimer::Chance {
            step: every,
            chance: chance.to_bits(),
        });
    }
    Some(BlockTimer::Exact(every))
}

/// What an interval's part is counted in.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Count {
    Secs,
    Ticks,
    /// So many a second (`2/s`).
    Rate,
    /// A number with no unit: a factor.
    Plain,
}

/// An interval's part worked out: `scale` times the setting (by index), or
/// `scale` alone, counted in `count`; `now` its value with the setting's value
/// now; `fixed` when it uses a setting in a way the engine can't follow (`1 /
/// rate`, `grow_time + 5s`), so it is worked out when the mod loads.
#[derive(Clone, Copy, Debug)]
struct Part {
    scale: f64,
    setting: Option<usize>,
    count: Count,
    now: f64,
    fixed: bool,
}

impl Part {
    fn number(x: f64, count: Count) -> Part {
        Part {
            scale: x,
            setting: None,
            count,
            now: x,
            fixed: false,
        }
    }
}

/// An interval of a block's timer: its value now, what it is counted in, and the
/// engine's form of it [blocks-1b]. `None` when it isn't a time above zero worked
/// out from numbers and the block's settings, or a whole count of ticks.
pub(crate) fn interval(
    e: ast::Expr<'_>,
    sig: &ComponentSig,
) -> Option<(f64, bool, crate::items::Interval)> {
    use crate::items::Interval;
    let p = part(e, sig)?;
    let ticks = p.count == Count::Ticks;
    if !(p.now.is_finite() && p.now > 0.0) || (ticks && p.now < 1.0) {
        return None;
    }
    let form = match p.setting {
        Some(i) if !p.fixed && p.scale.is_finite() && p.scale > 0.0 => Interval::Setting {
            setting: u16::try_from(i).ok()?,
            scale: p.scale.to_bits(),
            ticks,
            now: p.now.to_bits(),
        },
        _ if ticks => {
            if p.now.fract() != 0.0 || p.now > f64::from(u32::MAX) {
                return None;
            }
            Interval::Ticks(p.now as u32)
        }
        _ => Interval::Secs(p.now.to_bits()),
    };
    Some((p.now, ticks, form))
}

/// Whether an interval of a block's timer uses a setting in a way the engine can't
/// follow, so a change of it is felt only after a restart: the setting's name.
pub(crate) fn fixed_setting(e: ast::Expr<'_>, sig: &ComponentSig) -> Option<String> {
    let p = part(e, sig)?;
    if !p.fixed {
        return None;
    }
    e.0.descendant_tokens()
        .iter()
        .find(|t| t.kind == SyntaxKind::Ident && sig.setting(&t.text).is_some())
        .map(|t| t.text.clone())
}

/// [`interval`]'s working out of a part.
fn part(e: ast::Expr<'_>, sig: &ComponentSig) -> Option<Part> {
    use crate::ty::Ty;
    match e.kind() {
        ExprKind::Literal(t) => match t.kind {
            SyntaxKind::Quantity => {
                let digits = t.text.strip_suffix('t');
                if let Some(n) = digits.filter(|d| {
                    !d.is_empty()
                        && d.chars()
                            .all(|c| c.is_ascii_digit() || c == '_' || c == '.')
                }) {
                    return Some(Part::number(n.replace('_', "").parse().ok()?, Count::Ticks));
                }
                match crate::items::quantity(&t.text)? {
                    (x, Ty::Time) => Some(Part::number(x, Count::Secs)),
                    (x, Ty::Rate) => Some(Part::number(x, Count::Rate)),
                    _ => None,
                }
            }
            SyntaxKind::Int | SyntaxKind::Float => Some(Part::number(
                t.text.replace('_', "").parse().ok()?,
                Count::Plain,
            )),
            _ => None,
        },
        ExprKind::Name(t) => {
            let (i, s) = sig.setting(&t.text)?;
            let count = match s.ty {
                Ty::Time => Count::Secs,
                Ty::Rate => Count::Rate,
                Ty::Int | Ty::Float => Count::Plain,
                _ => return None,
            };
            Some(Part {
                scale: 1.0,
                setting: Some(i),
                count,
                now: setting_value(sig, &t.text)?,
                fixed: false,
            })
        }
        ExprKind::Paren(Some(x)) => part(x, sig),
        ExprKind::Binary {
            lhs: Some(a),
            op,
            rhs: Some(b),
        } => {
            let (x, y) = (part(a, sig)?, part(b, sig)?);
            let count = |x: Count, y: Count| match (x, y) {
                (Count::Plain, c) | (c, Count::Plain) => Some(c),
                (Count::Rate, Count::Secs) | (Count::Secs, Count::Rate) => Some(Count::Plain),
                _ => None,
            };
            // What a part that can't follow its setting becomes: its value now.
            let fixed = |now: f64, count: Count, setting: Option<usize>| Part {
                scale: now,
                setting,
                count,
                now,
                fixed: setting.is_some(),
            };
            let either = x.setting.or(y.setting);
            match op.text.as_str() {
                "*" => {
                    let c = count(x.count, y.count)?;
                    let now = x.now * y.now;
                    match (x.setting, y.setting) {
                        (Some(_), Some(_)) => Some(fixed(now, c, either)),
                        (Some(i), None) if !x.fixed => Some(Part {
                            scale: x.scale * y.now,
                            setting: Some(i),
                            count: c,
                            now,
                            fixed: false,
                        }),
                        (None, Some(i)) if !y.fixed => Some(Part {
                            scale: y.scale * x.now,
                            setting: Some(i),
                            count: c,
                            now,
                            fixed: false,
                        }),
                        _ => Some(fixed(now, c, either)),
                    }
                }
                "/" if y.now != 0.0 => {
                    // A count over a plain number keeps its count; a count over
                    // its own count is a plain number; a number over a time is
                    // no time.
                    let c = match (x.count, y.count) {
                        (c, Count::Plain) => c,
                        (a, b) if a == b => Count::Plain,
                        (Count::Plain, Count::Rate) => Count::Secs,
                        (Count::Plain, Count::Secs) => Count::Rate,
                        _ => return None,
                    };
                    let now = x.now / y.now;
                    match (x.setting, y.setting) {
                        (Some(i), None) if !x.fixed && y.count == Count::Plain => Some(Part {
                            scale: x.scale / y.now,
                            setting: Some(i),
                            count: c,
                            now,
                            fixed: false,
                        }),
                        _ => Some(fixed(now, c, either)),
                    }
                }
                "+" | "-" => {
                    if x.count != y.count {
                        return None;
                    }
                    let now = if op.text == "+" {
                        x.now + y.now
                    } else {
                        x.now - y.now
                    };
                    Some(fixed(now, x.count, either))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Why [`timer_form`] could not work out a block's timer, said where the item is read
/// [B4], each at its part: a name that is no setting of the block (P0471), an interval
/// that isn't worked out from numbers and settings (P0475, at `at`), a chance that is
/// no number from 0 to 1 (P0470). Else P0475.
pub fn timer_refused(
    h: ast::Handler<'_>,
    words: Words<'_>,
    sig: &ComponentSig,
    at: TextRange,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if let Some(x) = h.interval() {
        let ranged = match x.kind() {
            ExprKind::Binary {
                lhs: Some(a),
                op,
                rhs: Some(b),
            } if op.text == ".." && h.every_random().is_none() && words.chance(h).is_none() => {
                interval(a, sig).is_some() && interval(b, sig).is_some()
            }
            _ => interval(x, sig).is_some(),
        };
        if let Some(d) = not_setting(x, sig, "how often it runs") {
            out.push(d);
        } else if !ranged {
            out.push(how_often_unknown(at));
        }
    }
    if let Some(c) = words.chance(h) {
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
        "this compiler could not work out how often this block's timer runs: write a time above zero in seconds or minutes, or a whole count of ticks (`20t`), with numbers and the block's settings",
    )
}

/// P0446 (a warning): each interval of a block's timer that uses a setting in a way
/// the engine can't follow (`1 / fire_rate`, `grow_time + 5s`): it is worked out
/// when the mod loads, so a change of the setting is felt after a restart
/// [blocks-1b].
pub fn timer_fixed(h: ast::Handler<'_>, words: Words<'_>, sig: &ComponentSig) -> Vec<Diagnostic> {
    let Some(written) = h.interval() else {
        return Vec::new();
    };
    let parts = match written.kind() {
        ExprKind::Binary {
            lhs: Some(a),
            op,
            rhs: Some(b),
        } if op.text == ".." && h.every_random().is_none() && words.chance(h).is_none() => {
            vec![a, b]
        }
        _ => vec![written],
    };
    parts
        .into_iter()
        .filter_map(|x| {
            let name = fixed_setting(x, sig)?;
            Some(
                Diagnostic::warning(
                    "P0446",
                    x.range(),
                    format!(
                        "this interval is worked out when the mod loads: a change of `{name}` is felt after a restart"
                    ),
                )
                .help("the engine follows a setting in a block's timer as the setting times or over a number: `grow_time / 2`, `stages * 20t`"),
            )
        })
        .collect()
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

/// Whether a var of type `ty` of a component a block needs is kept in the engine's
/// item cells on the block (`manifold-item:cells`), not in its record [B3]: coins,
/// each in its own cell, and a map of items or coins (int keys), each entry's value
/// in a cell of its own while the record keeps the map's rows (what each shows).
pub fn held_in_cells(ty: crate::ty::Ty) -> bool {
    use crate::ty::Ty;
    match ty {
        Ty::Amount(_) => true,
        Ty::Map(kv) => kv.1.is_unique(),
        _ => false,
    }
}

/// The engine's block component schema kind (`data/block_components/*.ron`) of a var
/// of type `ty`, as the mod's codec writes it: a whole number and the like a zigzag
/// varint (`I64`), a float eight bytes (`F64`), a bool a byte, text a length and its
/// bytes (`String`), a plain enum its case (`U32`), an entity the engine's reference
/// (`EntityRef`), a list of these. `None` for a type the engine's block schema has
/// no kind for (an optional, a struct, a map, an asset, a place) [B3; blocks-1b].
pub fn block_schema_kind(ty: crate::ty::Ty) -> Option<String> {
    use crate::ty::Ty;
    Some(match ty {
        Ty::Int | Ty::Moment | Ty::TimeOfDay => "I64".into(),
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate => "F64".into(),
        Ty::Bool => "Bool".into(),
        Ty::Str => "String".into(),
        // Text is its message's bytes, a key and its arguments [C11; screens-text-1].
        Ty::Text => "List(U8)".into(),
        Ty::Enum(_) => "U32".into(),
        Ty::Entity => "EntityRef".into(),
        Ty::List(item) => format!("List({})", block_schema_kind(*item)?),
        _ => return None,
    })
}

/// What is wrong with block `block` needing `held`, a component of its own mod kept
/// on the block's cell [B3; blocks-1b], each at the need (P0456). The component
/// runs only when the block calls it, on its cell's record: it hears nothing, has
/// no settings (a block's are its type's), raises no event and does not wait; each
/// var is of a kind the engine's block schema holds, all of one audience. A block
/// that needs one offers no trait and does not wait: its cell's records are read
/// when one of its runs starts.
pub fn needed_by_block(
    block: &ComponentSig,
    need: &crate::items::NeedSig,
    held: &ComponentSig,
) -> Vec<Diagnostic> {
    let at = need.component_range;
    let name = &held.name;
    let mut why: Vec<String> = Vec::new();
    if held.client.is_some() {
        why.push(format!(
            "`{name}` is client code, which runs on players' machines"
        ));
    }
    if let Some(h) = held.handlers.first() {
        why.push(format!(
            "`{name}` hears `on {}`: a component kept on a block's cell runs only when the block calls it",
            h.event
        ));
    }
    if let Some(s) = held.settings.first() {
        why.push(format!(
            "`{name}` has a setting (`{}`): a block's settings are its type's, `let` in the block",
            s.name
        ));
    }
    if let Some(e) = held.events.first() {
        why.push(format!(
            "`{name}` raises `{}`: a block's events are its own",
            e.name
        ));
    }
    if let Some(f) = held.fns.iter().find(|f| f.waits) {
        why.push(format!(
            "`{name}.{}` waits: a component kept on a block's cell does not, in this compiler",
            f.name
        ));
    }
    if let Some(v) = held
        .vars
        .iter()
        .find(|v| block_schema_kind(v.ty).is_none() && !held_in_cells(v.ty))
    {
        why.push(format!(
            "`{name}.{}` is of a type a block's cell can't hold yet: a number, a bool, text, a plain enum, an entity, a list of them, coins, or a map of items or coins",
            v.name
        ));
    }
    // Coins are kept in the engine's cells on the block, which are not sent: a
    // `sync var` of them would show players nothing [B3].
    if let Some(v) = held.vars.iter().find(|v| {
        matches!(v.ty, crate::ty::Ty::Amount(_)) && v.audience != crate::items::Audience::Server
    }) {
        why.push(format!(
            "`{name}.{}` keeps coins on a block's cell, which players' machines are not sent: write `var`",
            v.name
        ));
    }
    // An amount isn't in the cell's record (it is in the engine's cells), so it has
    // no audience of the record's.
    let mut audiences = held
        .vars
        .iter()
        .filter(|v| !matches!(v.ty, crate::ty::Ty::Amount(_)))
        .map(|v| v.audience);
    // A cell has no owner's machine and no team: its record is the server's, every
    // player's with its chunk, or its viewers' [C4].
    if let Some(first) = audiences.next()
        && (matches!(
            first,
            crate::items::Audience::Owner | crate::items::Audience::Team(_)
        ) || audiences.any(|a| a != first))
    {
        why.push(format!(
            "`{name}`'s vars are all `sync var`, all `sync(viewers) var` or all `var` on a block's cell: one record has one audience"
        ));
    }
    if !block.offers.is_empty() {
        why.push(format!(
            "`{}` offers a trait: a block that needs a component does not, in this compiler",
            block.name
        ));
    }
    if let Some(f) = block.fns.iter().find(|f| f.waits) {
        why.push(format!(
            "`{}.{}` waits: a block that needs a component does not, in this compiler",
            block.name, f.name
        ));
    }
    // One record a cell for each component: needed once by a block.
    if block
        .needs
        .iter()
        .filter(|n| n.component == need.component)
        .count()
        > 1
    {
        why.push(format!("`{}` needs `{name}` twice", block.name));
    }
    why.into_iter()
        .map(|w| {
            Diagnostic::error("P0456", at, w).help(
                "a block's `needs` keeps a component's vars on its cell, which the block changes through the component's functions",
            )
        })
        .collect()
}

/// P0518 (a warning): a chance written as an `if` in a block's timer [B4]. It is
/// rolled in the handler each time the timer runs, where a chance in the header is
/// drawn for the block's type at once, with nothing run between. Said when the
/// handler is the `if` alone (`if random(in: 0..99) < 5 { … }`), or opens with one
/// that leaves it (`if random(in: 0.0..1.0) >= 0.25 { return }`), the draw a number
/// from a range written in numbers, and what it is compared with a number (or a
/// setting, under a draw from 0 to 1). The fix moves it into the header: `chance:`
/// on an exact timer, times the chance a timer has, or a `~` timer's average over
/// it. A range timer has nowhere to take it, so nothing is said there.
pub fn chance_in_if(
    h: ast::Handler<'_>,
    words: Words<'_>,
    sig: &ComponentSig,
    form: &crate::items::BlockTimer,
) -> Option<Diagnostic> {
    use crate::items::BlockTimer;
    // A block's own function named `random` is an ordinary call.
    if matches!(form, BlockTimer::Range(..)) || sig.fns.iter().any(|f| f.name == "random") {
        return None;
    }
    let stmts: Vec<ast::Stmt<'_>> = h.body()?.stmts().collect();
    let ast::Stmt::If(first) = *stmts.first()? else {
        return None;
    };
    if first.else_branch().is_some() || first.let_binding().is_some() || first.if_mod().is_some() {
        return None;
    }
    let cond = first.cond()?;
    let then = first.then_block()?;
    let start = first.0.token_text("if")?.range.start;
    // The chance the rest runs with, and the body without the `if`.
    let (chance, body) = if stmts.len() == 1 {
        let inner = unwrapped(then.0)?;
        let at = TextRange::new(start, written(then.0)?.end);
        (drawn_chance(cond, sig)?, edit(at, inner))
    } else if let [ast::Stmt::Return(r)] = then.stmts().collect::<Vec<_>>().as_slice()
        && r.value().is_none()
    {
        let next = written(stmts[1].syntax())?.start;
        (
            drawn_chance(cond, sig)?.not(),
            edit(TextRange::new(start, next), ""),
        )
    } else {
        return None;
    };
    if !(chance.now() > 0.0 && chance.now() < 1.0) {
        return None;
    }
    let interval = h.interval()?;
    let every = written(interval.0)?;
    let every_text = interval.0.text().trim().to_string();
    // The host's word for a timer's chance (`chance`).
    let word = words
        .0
        .trigger_options
        .iter()
        .find(|(_, d)| d.class == TriggerOptionClass::Chance)
        .map(|(w, _)| w.as_str())?;
    let (header, head) = match form {
        BlockTimer::Exact(_) => {
            let c = chance.text(false);
            (
                format!("{every_text}, {word}: {c}"),
                edit(
                    TextRange::new(every.end, every.end),
                    format!(", {word}: {c}"),
                ),
            )
        }
        BlockTimer::Chance { .. } => {
            let had = words.chance(h)?;
            let product = match (literal(had), &chance) {
                (Some(a), Chance::Number(c)) => short(a * c),
                _ => format!("{} * {}", operand(had), chance.text(true)),
            };
            (
                format!("{every_text}, {word}: {product}"),
                edit(written(had.0)?, product),
            )
        }
        BlockTimer::Memoryless(_) => {
            let longer = format!("{} / {}", operand(interval), chance.text(true));
            (format!("~{longer}"), edit(every, longer))
        }
        BlockTimer::Range(..) => return None,
    };
    Some(
        Diagnostic::warning(
            "P0518",
            written(cond.0)?,
            "this chance is rolled in the handler, every time the timer runs: in the timer's header, it is drawn for the block's type at once and nothing runs between",
        )
        .help(format!("move it into the header: `on every {header}`"))
        .fix_edits("Move the chance into the timer's header", vec![head, body]),
    )
}

/// A chance [`chance_in_if`] moves: a number, or a setting (`not`: one minus it).
enum Chance {
    Number(f64),
    Setting { name: String, now: f64, not: bool },
}

impl Chance {
    fn now(&self) -> f64 {
        match self {
            Chance::Number(x) => *x,
            Chance::Setting { now, not: true, .. } => 1.0 - now,
            Chance::Setting { now, .. } => *now,
        }
    }

    /// The chance of the other rolls.
    fn not(self) -> Chance {
        match self {
            Chance::Number(x) => Chance::Number(1.0 - x),
            Chance::Setting { name, now, not } => Chance::Setting {
                name,
                now,
                not: !not,
            },
        }
    }

    /// As the header writes it; `beside` when it stands next to `*` or `/`.
    fn text(&self, beside: bool) -> String {
        match self {
            Chance::Number(x) => short(*x),
            Chance::Setting {
                name, not: false, ..
            } => name.clone(),
            Chance::Setting { name, .. } if beside => format!("(1 - {name})"),
            Chance::Setting { name, .. } => format!("1 - {name}"),
        }
    }
}

/// The chance that `cond`, a draw compared with a bound (`random(in: 0..99) < 5`,
/// `0.1 > random(in: 0.0..1.0)`), holds.
fn drawn_chance(cond: ast::Expr<'_>, sig: &ComponentSig) -> Option<Chance> {
    let ExprKind::Binary {
        lhs: Some(a),
        op,
        rhs: Some(b),
    } = cond.kind()
    else {
        return None;
    };
    // The draw on the left.
    let (range, bound, op) = match (draw(a), draw(b)) {
        (Some(r), None) => (r, b, op.text.as_str()),
        (None, Some(r)) => (
            r,
            a,
            match op.text.as_str() {
                "<" => ">",
                "<=" => ">=",
                ">" => "<",
                ">=" => "<=",
                _ => return None,
            },
        ),
        _ => return None,
    };
    if !matches!(op, "<" | "<=" | ">" | ">=") {
        return None;
    }
    let (lo, hi, whole) = range;
    let under = matches!(op, "<" | "<=");
    // A setting, under a draw from 0 to 1: the setting is the chance.
    if let ExprKind::Name(t) = bound.kind() {
        let (_, s) = sig.setting(&t.text)?;
        if whole || lo != 0.0 || hi != 1.0 || s.ty != crate::ty::Ty::Float {
            return None;
        }
        return Some(Chance::Setting {
            name: t.text.clone(),
            now: setting_value(sig, &t.text)?,
            not: !under,
        });
    }
    let t = literal(bound)?;
    let p = if whole {
        let n = hi - lo + 1.0;
        let less = (t.ceil() - lo).clamp(0.0, n);
        let at_most = (t.floor() - lo + 1.0).clamp(0.0, n);
        match op {
            "<" => less / n,
            "<=" => at_most / n,
            ">" => (n - at_most) / n,
            _ => (n - less) / n,
        }
    } else {
        let f = ((t - lo) / (hi - lo)).clamp(0.0, 1.0);
        if under { f } else { 1.0 - f }
    };
    Some(Chance::Number(p))
}

/// `random(in: a..b)` (or `a until b`) of numbers written out: its least and
/// greatest values, and whether it draws whole numbers.
fn draw(e: ast::Expr<'_>) -> Option<(f64, f64, bool)> {
    let ExprKind::Call {
        callee: Some(callee),
        args,
    } = e.kind()
    else {
        return None;
    };
    if !matches!(callee.kind(), ExprKind::Name(t) if t.text == "random") {
        return None;
    }
    let [arg] = args.as_slice() else {
        return None;
    };
    if arg.label().is_none_or(|l| l.text != "in") {
        return None;
    }
    let ExprKind::Binary {
        lhs: Some(a),
        op,
        rhs: Some(b),
    } = arg.value()?.kind()
    else {
        return None;
    };
    let whole = is_int(a) && is_int(b);
    let (lo, mut hi) = (literal(a)?, literal(b)?);
    match op.text.as_str() {
        "until" if whole => hi -= 1.0,
        "until" | ".." => {}
        _ => return None,
    }
    (hi > lo).then_some((lo, hi, whole))
}

/// A number written out, with a sign or not.
fn literal(e: ast::Expr<'_>) -> Option<f64> {
    match e.kind() {
        ExprKind::Literal(t) if matches!(t.kind, SyntaxKind::Int | SyntaxKind::Float) => {
            t.text.replace('_', "").parse().ok()
        }
        ExprKind::Prefix {
            op,
            operand: Some(x),
        } if op.text == "-" => literal(x).map(|v| -v),
        ExprKind::Paren(Some(x)) => literal(x),
        _ => None,
    }
}

fn is_int(e: ast::Expr<'_>) -> bool {
    match e.kind() {
        ExprKind::Literal(t) => t.kind == SyntaxKind::Int,
        ExprKind::Prefix {
            operand: Some(x), ..
        }
        | ExprKind::Paren(Some(x)) => is_int(x),
        _ => false,
    }
}

/// A chance as the header writes it: at most six places, trailing zeros dropped.
fn short(x: f64) -> String {
    let s = format!("{x:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "0" {
        format!("{x}")
    } else {
        s.to_string()
    }
}

/// `e` as it is written, in brackets when it is a sum or a difference, to stand
/// beside `*` or `/`.
fn operand(e: ast::Expr<'_>) -> String {
    let text = e.0.text().trim().to_string();
    match e.kind() {
        ExprKind::Binary { op, .. } if !matches!(op.text.as_str(), "*" | "/") => {
            format!("({text})")
        }
        _ => text,
    }
}

/// From a node's first token to its last, its trivia left out.
fn written(n: &patina_syntax::SyntaxNode) -> Option<TextRange> {
    let tokens = n.descendant_tokens();
    let mut code = tokens.iter().filter(|t| !t.kind.is_trivia());
    let first = code.next()?;
    let last = code.next_back().unwrap_or(first);
    Some(TextRange::new(first.range.start, last.range.end))
}

/// What a block (`{ … }`) holds, as the code it stands in writes it: one level
/// less deep, from where the `if` stood. `None` for a block not laid out as the
/// formatter lays one out.
fn unwrapped(block: &patina_syntax::SyntaxNode) -> Option<String> {
    let text = block.text();
    let inner = &text[text.find('{')? + 1..text.rfind('}')?];
    if !inner.contains('\n') {
        return Some(inner.trim().to_string());
    }
    let lines: Vec<&str> = inner.split('\n').collect();
    let (first, rest) = lines.split_first()?;
    let (closing, lines) = rest.split_last()?;
    if !first.trim().is_empty() || !closing.trim().is_empty() || lines.is_empty() {
        return None;
    }
    // The `}` stands where the `if` did.
    let outer = closing.len();
    let depth = |l: &&str| l.len() - l.trim_start().len();
    let deepest = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(depth)
        .min()?;
    let cut = deepest.saturating_sub(outer);
    let out: Vec<&str> = lines
        .iter()
        .map(|l| if l.trim().is_empty() { "" } else { &l[cut..] })
        .collect();
    Some(out.join("\n").trim_start().to_string())
}

fn edit(range: TextRange, insert: impl Into<String>) -> Edit {
    Edit {
        range,
        insert: insert.into(),
        file: None,
    }
}

/// The name of the function the compiler makes for the world check a block timer's
/// code opens with ([`world_check`]): the timer's handler's name and `#check`
/// (`Bloom.every ~grow_time#check`), a name no function of a component can have.
pub fn world_check_name(handler: &str) -> String {
    format!("{handler}#check")
}

/// The check a block timer's code opens with, when it reads only the world: the
/// condition of a first statement `if … { return }` with no `else`, made of the
/// world's own values (`world.clock.is_night`, `world.clock.now`: a `host let` on
/// the world or on a value the world gives that is nothing but a scope, like its
/// clock), values written out, and `!`, `&&`, `||`, `min`, `max` and the
/// comparisons. Nothing in it can fail, and it reads nothing of the block, its
/// settings or the run, so every block of the type due in one world in one tick
/// gets the same answer: it can be checked once for them all (the engine note of
/// [B4]).
///
/// `None` for any other opening, or a check that reads anything else.
pub fn world_check<'a>(
    body: &'a crate::thir::TypedBody,
    prelude: &crate::prelude::HostPrelude,
) -> Option<&'a crate::thir::Expr> {
    use crate::thir::Stmt;
    let Some(Stmt::If {
        cond,
        then,
        otherwise,
        ..
    }) = body.stmts.first()
    else {
        return None;
    };
    let returns = matches!(then.as_slice(), [Stmt::Return { value: None, .. }]);
    (returns && otherwise.is_empty() && reads_only_the_world(cond, prelude)).then_some(cond)
}

/// The function [`world_check`]'s check is made into: of the timer's component,
/// named [`world_check_name`], taking nothing and giving whether the timer's code
/// would return there (`true`: its blocks in that world do nothing this tick).
pub fn world_check_body(
    timer_code: &crate::thir::TypedBody,
    handler: &str,
    prelude: &crate::prelude::HostPrelude,
) -> Option<crate::thir::TypedBody> {
    use crate::thir::{BodyKind, Stmt, TypedBody};
    let cond = world_check(timer_code, prelude)?;
    Some(TypedBody {
        qualified: world_check_name(handler),
        component: timer_code.component.clone(),
        component_index: timer_code.component_index,
        kind: BodyKind::Fn,
        event: String::new(),
        locals: Vec::new(),
        params: Vec::new(),
        ret: crate::ty::Ty::Bool,
        fails: None,
        stmts: vec![Stmt::Return {
            value: Some(cond.clone()),
            range: cond.range,
        }],
        range: cond.range,
        header: timer_code.header,
    })
}

/// Whether `e` reads only the world, and nothing in it can fail ([`world_check`]).
fn reads_only_the_world(e: &crate::thir::Expr, prelude: &crate::prelude::HostPrelude) -> bool {
    use crate::thir::{BinOp, ExprKind as K, UnOp};
    match &e.kind {
        K::Int(_) | K::Float(_) | K::Bool(_) | K::Str(_) | K::EnumCase(..) => true,
        K::Unary(UnOp::Not, x) => reads_only_the_world(x, prelude),
        // A number written below zero.
        K::Unary(UnOp::Neg, x) => matches!(x.kind, K::Int(_) | K::Float(_)),
        K::Binary(op, a, b) => {
            matches!(
                op,
                BinOp::Eq
                    | BinOp::Ne
                    | BinOp::Lt
                    | BinOp::Le
                    | BinOp::Gt
                    | BinOp::Ge
                    | BinOp::And
                    | BinOp::Or
                    | BinOp::Min
                    | BinOp::Max
            ) && reads_only_the_world(a, prelude)
                && reads_only_the_world(b, prelude)
        }
        K::HostCall { .. } => world_value(e, prelude),
        _ => false,
    }
}

/// Whether `e` is `world`, or a `host let` read on a value that is only a scope of
/// it (`world.clock`, `world.clock.is_night`).
fn world_value(e: &crate::thir::Expr, prelude: &crate::prelude::HostPrelude) -> bool {
    use crate::prelude::MemberKind;
    use crate::thir::ExprKind as K;
    let K::HostCall {
        binding,
        receiver,
        args,
        missing: None,
    } = &e.kind
    else {
        return false;
    };
    if !args.is_empty() {
        return false;
    }
    if prelude.global("world").is_some_and(|w| w.id == *binding) {
        return true;
    }
    let Some(m) = prelude.binding(*binding) else {
        return false;
    };
    let scope = matches!(receiver.ty, crate::ty::Ty::Host(h) if h.repr == crate::ty::Repr::Unit);
    m.kind == MemberKind::Let
        && m.fails.is_none()
        && !m.pending
        && m.target.is_some()
        && scope
        && world_value(receiver, prelude)
}
