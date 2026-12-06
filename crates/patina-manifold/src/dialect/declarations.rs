//! Manifold's rules for its kinds' declarations, as the core reads them
//! ([`patina_sema::dialect::Dialect::item`]): what a `block`, an `item`, a `brush`, a
//! `gizmo for` and a `client component` may declare and hear, and the kind data a
//! block and an item keep on their units (`BlockSig`, [`ItemSig`]).
//!
//! The core reads every kind's declaration alike, and asks the dialect at each step
//! ([`ItemStep`]): the head (a block joins its definition file [B1], an item is
//! `Carried` or not [O6], editor code takes no mark [E1]), each member (a block keeps
//! no `var` [B2], an item no `needs` [items-1], editor code no state [E1 to E6]), each
//! var (an item's merge rule [items-1, R2]), each handler (the events each kind hears)
//! and the unit once read (a block's `use` and states [B1, B2]).

use patina_sema::blocks;
use patina_sema::diag::{Diagnostic, common};
use patina_sema::dialect::{HandlerForm, HandlerHead, ItemApi, ItemStep};
use patina_sema::items::{
    Audience, HandlerSig, ItemSig, MergeRule, UnitSig, VarSig, a_type, closest,
};
use patina_sema::prelude::HostPrelude;
use patina_sema::runs::first_mark;
use patina_sema::surface::{ModifierClass, TriggerOptionClass, VarClauseClass};
use patina_sema::ty::Ty;
use patina_syntax::TextRange;
use patina_syntax::ast::{self, Member};

use crate::kinds::ManifoldKinds;

/// The item hook: Manifold's rules at each step of reading a declaration.
pub fn item(cx: &mut ItemApi<'_, '_>, step: ItemStep<'_, '_>) -> bool {
    match step {
        ItemStep::Head => head(cx),
        ItemStep::Member(m) => member(cx, m),
        ItemStep::Var {
            member,
            index,
            broken,
        } => {
            var(cx, member, index, broken);
            true
        }
        ItemStep::Handler(h) => handler(cx, h),
        ItemStep::Timer { handler, sig } => {
            timer(cx, handler, sig);
            true
        }
        ItemStep::Heard { handler, sig } => {
            heard(cx, handler, sig);
            true
        }
        ItemStep::Done => {
            done(cx);
            true
        }
    }
}

/// The declaration's head: editor code takes no mark and offers nothing [E1]; a
/// block joins its definition [B1]; an item's `Carried` is no trait, and it takes no
/// mark [O6; items-1].
fn head(cx: &mut ItemApi<'_, '_>) -> bool {
    let item = cx.item();
    let word = item.word().map(|w| w.text.clone()).unwrap_or_default();
    if cx.unit().is_editor() {
        editor_word(cx, &word);
    }
    if cx.unit().is_brush() {
        if let Some(t) = cx.traits().first() {
            let at = t.range;
            cx.report(Diagnostic::error(
                "P0931",
                at,
                format!("a {word} offers no traits: its code runs in the editor, on no entity"),
            ));
        }
        cx.take_traits();
    }
    if cx.unit().is_gizmo()
        && let Some(q) = item.target().and_then(|t| t.qualifier())
    {
        cx.report(Diagnostic::error(
            "P0945",
            q.range,
            format!("a {word} for another mod's component isn't built in this compiler yet"),
        ));
        return false;
    }
    // What follows is said of a declaration with a name.
    if cx.unit().name.is_empty() {
        return false;
    }
    if cx.unit().is_block() {
        let Some(name) = item.name() else {
            return false;
        };
        let mut found = Vec::new();
        let sig = blocks::block_sig(item, name, cx.cx(), &mut found);
        for d in found {
            cx.report(d);
        }
        cx.unit_mut().ext.insert(sig);
    }
    if cx.unit().is_item() {
        let keyword = item.word().map_or(cx.unit().name_range, |k| k.range);
        let carried = cx.take_trait("Carried").is_some();
        cx.unit_mut().ext.insert(ItemSig {
            carried,
            merge: Vec::new(),
            keyword,
        });
        if let Some(m) = first_mark(item) {
            cx.report(
                Diagnostic::error("P0881", m.range, format!("an {word} takes no `{}`", m.text))
                    .help("an item's code runs on the server, for its kind's stacks")
                    .fix(format!("Remove {}", m.text), m.range, String::new()),
            );
        }
    }
    true
}

/// Editor code takes no `pub` and no modifier.
fn editor_word(cx: &mut ItemApi<'_, '_>, word: &str) {
    if let Some(m) = first_mark(cx.item()) {
        cx.report(
            Diagnostic::error(
                "P0930",
                m.range,
                format!("a `{word}` is editor code: it takes no `{}`", m.text),
            )
            .help("editor code runs in the editor only, for players with the editor permission")
            .fix(format!("Remove {}", m.text), m.range, String::new()),
        );
    }
}

/// A member the kind can't have: said, and read no further. Editor code's `upgrade`
/// is still read, as the checker always has.
fn member(cx: &mut ItemApi<'_, '_>, m: Member<'_>) -> bool {
    let unit = cx.unit();
    // Editor code keeps nothing and runs on no entity of its own: a brush has
    // settings (its stroke's options), `on stroke`, `fn cell` and functions; a gizmo
    // `on draw` and functions, and reads its component's settings and vars [E1 to E6].
    let editor = match m {
        Member::Var(_) | Member::Needs(_) | Member::Event(_) | Member::Upgrade(_) => {
            unit.is_editor()
        }
        Member::Setting(_) => unit.is_gizmo(),
        _ => false,
    };
    if editor {
        let keyword = cx.item().word().map(|w| w.range);
        let d = editor_member(cx.unit(), m, keyword);
        cx.report(d);
        return matches!(m, Member::Upgrade(_));
    }
    // An item keeps no `needs` or events of its own [items-1]. Its `upgrade(old)`
    // runs where a stack's values saved by an older release migrate (R12.1).
    if unit.is_item()
        && let Member::Needs(_) | Member::Event(_) = m
    {
        cx.report(item_member(m));
        return false;
    }
    if unit.is_block() {
        match m {
            // A block's state is its definition's [B2]; a component it needs is kept
            // on its cell (B3; checked in `blocks::needs_on_blocks`).
            Member::Var(v) => {
                let d = blocks::var_in_block(v, cx.unit(), cx.cx().src);
                cx.report(d);
                return false;
            }
            Member::Upgrade(u) => {
                cx.report(
                    Diagnostic::error(
                        "P0457",
                        u.keyword().map_or(u.range(), |k| k.range),
                        "a block keeps nothing of its own to upgrade: its state is its definition's properties",
                    )
                    .help("rename a property with `was` in the definition"),
                );
                return false;
            }
            _ => {}
        }
    }
    true
}

/// A member editor code can't have [E1 to E6]: said at its first word.
fn editor_member(sig: &UnitSig, member: Member<'_>, keyword: Option<TextRange>) -> Diagnostic {
    let (word, at) = match member {
        Member::Var(v) => ("var", v.syntax().tokens().next().map(|t| t.range)),
        Member::Setting(x) => ("let", x.syntax().tokens().next().map(|t| t.range)),
        Member::Needs(n) => ("needs", n.syntax().token_text("needs").map(|t| t.range)),
        Member::Event(e) => ("event", e.syntax().token_text("event").map(|t| t.range)),
        Member::Upgrade(u) => ("upgrade", u.keyword().map(|t| t.range)),
        Member::Fn(f) => ("fn", f.syntax().token_text("fn").map(|t| t.range)),
        Member::Handler(h) => ("on", h.keyword().map(|t| t.range)),
    };
    let at = at.or(keyword).unwrap_or(sig.name_range);
    let d = Diagnostic::error(
        "P0940",
        at,
        if sig.is_brush() {
            format!(
                "a brush has no `{word}`: it keeps nothing between strokes and runs on no entity"
            )
        } else {
            format!(
                "`{}` has no `{word}` of its own: it reads its component's",
                sig.name
            )
        },
    );
    if sig.is_brush() {
        d.help("a brush has settings (its options in Tool Options), `on stroke`, `fn cell` and functions")
    } else {
        d.help("a gizmo has `on draw` and functions; its handles set the component's settings")
    }
}

/// A member an item can't have [items-1]: `needs` or an event of its own.
fn item_member(member: Member<'_>) -> Diagnostic {
    let (what, at) = match member {
        Member::Needs(n) => ("a `needs`", n.syntax().range),
        Member::Event(e) => ("events of its own", e.syntax().range),
        _ => ("this", TextRange::default()),
    };
    Diagnostic::error(
        "P0880",
        at,
        format!("an item has no {what} in this compiler yet"),
    )
    .help("an item keeps vars and settings, and hears `equipped`, `unequipped` and `load`")
}

/// A var as read: an item's or client code's goes where its stack or its machine is
/// [O6, P6], and an item's merges by its rule [items-1, R2]; only an item's var has
/// a merge rule.
fn var(cx: &mut ItemApi<'_, '_>, v: ast::VarMember<'_>, index: usize, broken: bool) {
    let is_item = cx.unit().is_item();
    if broken {
        if is_item && let Some(item) = cx.unit_mut().ext.get_mut::<ItemSig>() {
            item.merge.push(MergeRule::Keep);
        }
        return;
    }
    let Some(var) = cx.unit().vars.get(index).cloned() else {
        return;
    };
    // An item's vars go where its stack goes: to everyone who sees it, or to its
    // holder [O6]. Neither a screen nor a team is about an item [C4, M6].
    if (is_item || cx.unit().client.is_some())
        && matches!(var.audience, Audience::Viewers | Audience::Team(_))
        && let Some(s) = cx.cx().words().sync(v.modifiers())
    {
        cx.report(
            Diagnostic::error(
                "P0406",
                s.range,
                format!(
                    "{} var is `sync` or `sync(owner)`: no screen and no team is about {}",
                    if is_item {
                        "an item's"
                    } else {
                        "client code's"
                    },
                    if is_item {
                        "an item"
                    } else {
                        "one machine's state"
                    }
                ),
            )
            .help("write `sync var` or `sync(owner) var`"),
        );
    }
    if is_item {
        let mut found = Vec::new();
        let rule = item_var(v, &var, cx.prelude(), &mut found);
        for d in found {
            cx.report(d);
        }
        if let Some(item) = cx.unit_mut().ext.get_mut::<ItemSig>() {
            item.merge.push(rule);
        }
    } else if let Some(at) = cx
        .cx()
        .words()
        .clause(v, VarClauseClass::Merge)
        .map(|c| c.range())
    {
        cx.report(
            Diagnostic::error("P0879", at, "`merge` is for an item's vars")
                .help("it says what a stack merged from two holds")
                .fix("Remove the merge rule", at, String::new()),
        );
    }
}

/// Whether an item var of type `ty` can be kept on a stack (as an item field type):
/// numbers, quantities, text, enums, places, assets, records and collections of them;
/// never an entity, a player, a held value or a task [items-1, P0877].
pub fn item_keepable(ty: Ty) -> bool {
    use patina_sema::ty::Repr;
    match ty {
        Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Str
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Spin
        | Ty::Rate
        | Ty::Moment
        | Ty::Enum(_)
        | Ty::Error => true,
        t if t.is_clock() => true,
        Ty::Host(h) => {
            h.repr == Repr::Asset || h.repr.is_layout("point") || h.repr.is_layout("blockpos")
        }
        Ty::Opt(inner) | Ty::List(inner) => item_keepable(*inner),
        Ty::Map(kv) => item_keepable(kv.0) && item_keepable(kv.1),
        Ty::Struct(st) => st.fields.iter().all(|(_, t)| item_keepable(*t)),
        Ty::Payload(p) => p
            .cases
            .iter()
            .flat_map(|c| c.1.iter())
            .all(|(_, t)| item_keepable(*t)),
        _ => false,
    }
}

/// Whether a value of `ty` merges by `.mean`, `.min` and `.max`: a number.
fn item_number(ty: Ty) -> bool {
    matches!(
        ty,
        Ty::Int
            | Ty::Float
            | Ty::Angle
            | Ty::Time
            | Ty::Distance
            | Ty::Speed
            | Ty::Acceleration
            | Ty::Spin
            | Ty::Rate
            | Ty::Moment
            | Ty::Error
    ) || ty.is_clock()
}

/// An item var's merge rule, checked [items-1, R2], and its type checked as one a
/// stack keeps [P0877].
fn item_var(
    v: ast::VarMember<'_>,
    var: &VarSig,
    prelude: &HostPrelude,
    diags: &mut Vec<Diagnostic>,
) -> MergeRule {
    if !item_keepable(var.ty) {
        diags.push(
            Diagnostic::error(
                "P0877",
                v.ty().map_or(var.name_range, |t| t.range()),
                format!(
                    "a stack can't keep {}: an item var holds numbers, text, enums, places, \
                     assets, records and lists of them",
                    a_type(prelude, var.ty)
                ),
            )
            .help("an entity or a player stays with its component: keep it on the holder's"),
        );
    }
    let Some(word) = prelude
        .words()
        .clause(v, VarClauseClass::Merge)
        .and_then(|c| c.case())
    else {
        return MergeRule::Keep;
    };
    let rule = match word.text.as_str() {
        "keep" => MergeRule::Keep,
        "mean" => MergeRule::Mean,
        "min" => MergeRule::Min,
        "max" => MergeRule::Max,
        "equal" => MergeRule::Equal,
        other => {
            let mut d = Diagnostic::error(
                "P0874",
                word.range,
                format!(
                    "there is no merge rule `.{other}`: `.keep`, `.mean`, `.min`, `.max` or `.equal`"
                ),
            );
            if let Some(c) = closest(other, ["keep", "mean", "min", "max", "equal"].into_iter()) {
                d = d.fix(format!("change it to `.{c}`"), word.range, c.to_string());
            }
            diags.push(d);
            return MergeRule::Keep;
        }
    };
    if matches!(rule, MergeRule::Mean | MergeRule::Min | MergeRule::Max) && !item_number(var.ty) {
        diags.push(
            Diagnostic::error(
                "P0874",
                word.range,
                format!(
                    "`.mean`, `.min` and `.max` merge numbers; `{}` is {}",
                    var.name,
                    a_type(prelude, var.ty)
                ),
            )
            .help("`.keep` keeps the value of the stack merged into; `.equal` keeps stacks apart"),
        );
    }
    if rule == MergeRule::Equal && var.audience == Audience::Server {
        diags.push(
            Diagnostic::error(
                "P0875",
                word.range,
                format!(
                    "`.equal` makes `{}` decide whether stacks merge, so the player's machine \
                     must see it: make it `sync var`",
                    var.name
                ),
            )
            .help("the player's machine predicts merges, and sees only synced vars"),
        );
    }
    rule
}

/// The events a handler of the unit may hear, before the core reads it: editor
/// code's own [E2, E5], an item's [items-1], a request (none to a block or an item
/// [A7]), and the core's and Manifold's handler forms where a block or client code
/// has none [T5, D5, P6].
fn handler(cx: &mut ItemApi<'_, '_>, head: &HandlerHead<'_>) -> bool {
    let h = head.handler;
    let range = h.event_range();
    let unit = cx.unit();
    let profile = cx.prelude().words().0;
    // Editor code hears its own event, and only that; no other code hears either.
    let own = unit
        .kind()
        .and_then(|k| profile.kind(k.word(profile)?))
        .and_then(|k| k.hears.only.clone());
    if let Some(own) = &own
        && (head.request.is_some() || head.event != *own)
    {
        let brush = unit.is_brush();
        let what = if brush { "a brush" } else { "a gizmo" };
        let d = Diagnostic::error("P0941", range, format!("{what} hears only `on {own}`"));
        cx.report(if brush {
            d.help("`on stroke(area: BrushArea)` runs while you hover, for the preview, and once more when you let go")
        } else {
            d.help("`on draw(selected: bool)` runs each editor frame for every entity with the component")
        });
        return false;
    }
    let editors = profile
        .kinds
        .values()
        .filter_map(|k| k.hears.only.as_deref());
    if own.is_none() && head.request.is_none() && editors.clone().any(|e| e == head.event) {
        let stroke = head.event == "stroke";
        cx.report(
            Diagnostic::error(
                "P0942",
                range,
                if stroke {
                    "`stroke` is a brush's: a component's code runs in the game"
                } else {
                    "`draw` is a gizmo's: a component's code runs in the game"
                },
            )
            .help(if stroke {
                "write it in a `brush`, which paints the world in the editor"
            } else {
                "write it in a `gizmo for` the component, which draws handles in the editor"
            }),
        );
        return false;
    }
    let (block, item) = (unit.is_block(), unit.is_item());
    if let Some(name) = head.request {
        if block || item {
            cx.report(Diagnostic::error(
                "P0458",
                name.range,
                format!(
                    "a request to {} isn't built in this compiler yet",
                    if item { "an item" } else { "a block" }
                ),
            ));
            return false;
        }
        return true;
    }
    if item && !item_hears(cx, head) {
        return false;
    }
    // A form a block or client code has none of: `on tick` and `on start`.
    let form = match &head.form {
        Some(HandlerForm::Host(word, _)) if word == "tick" => "tick",
        Some(HandlerForm::Start) => "start",
        _ => return true,
    };
    let client = cx.unit().client.is_some();
    if !block && !client {
        return true;
    }
    if let Some(p) = cx
        .prelude()
        .words()
        .marked(h.modifiers(), ModifierClass::Rollback)
    {
        cx.report(common::rollback_on_wrong_event(
            cx.prelude().words(),
            p.range,
            &head.event,
        ));
    }
    if block {
        let (message, help) = if form == "tick" {
            (
                "a block has no `on tick`: its timers run at an interval the engine keeps",
                "write how often it runs: `on every 1t`, or `on every 0.05s`",
            )
        } else {
            (
                "a block has no `on start`: its cells start at its block type's values",
                "a block's code runs from its timers and the events its type hears",
            )
        };
        cx.report(Diagnostic::error("P0475", range, message).help(help));
    } else {
        cx.report(common::local_hears(cx.prelude().words(), range, form));
    }
    false
}

/// An item hears its own events, `equipped`, `unequipped` and `load`, by their short
/// names, and no timer: it starts a task instead [O6; items-1]. A press or a release
/// of an action is heard by the item it is pressed for, and the end of a motion by
/// the item whose reaction started it [items-1, R8; owner, 2026-12-05, Q42].
fn item_hears(cx: &mut ItemApi<'_, '_>, head: &HandlerHead<'_>) -> bool {
    let range = head.handler.event_range();
    let heard = head.event.as_str();
    if heard == "every" {
        cx.report(
            Diagnostic::error(
                "P0872",
                range,
                "items have no `on every`: `start` a task in `on equipped`, and it ends on unequip",
            )
            .help("a task an item starts belongs to the item, and stops when it does"),
        );
        return false;
    }
    let prelude = cx.prelude();
    if !matches!(heard, "press" | "release" | "entity.motion.ended")
        && prelude.event(&format!("Item.{heard}")).is_none()
    {
        let known: Vec<&str> = prelude
            .events
            .iter()
            .filter_map(|e| e.name.strip_prefix("Item."))
            .collect();
        let mut d = Diagnostic::error(
            "P0873",
            range,
            format!("an item hears only its own events: `on {heard}` is not one"),
        )
        .help(format!("events an item hears: {}", known.join(", ")));
        if let Some(close) = closest(heard, known.iter().copied()) {
            d = d.fix(format!("change it to `{close}`"), range, close);
        }
        cx.report(d);
        return false;
    }
    true
}

/// A timer as read: a block's runs as the engine is told it [B4]; an entity's runs
/// exactly, with no `~` and no `chance:`.
fn timer(cx: &mut ItemApi<'_, '_>, h: ast::Handler<'_>, sig: &mut HandlerSig) {
    let words = cx.prelude().words();
    if !cx.unit().is_block() {
        if let Some(at) = h.every_random().map(|t| t.range).or(words
            .option(h, TriggerOptionClass::Chance)
            .map(|o| o.range()))
        {
            cx.report(
                Diagnostic::error(
                    "P0451",
                    at,
                    "a component's `on every` runs exactly: `~` and `chance:` are for a block's timers",
                )
                .help("write how often it runs: `on every 8min`"),
            );
        }
        return;
    }
    let Some(how_often) = h.interval() else {
        return;
    };
    let unit = cx.unit();
    let form = blocks::timer_form(h, words, unit);
    let found: Vec<Diagnostic> = match &form {
        None => blocks::timer_refused(h, words, unit, how_often.range()),
        Some(f) => blocks::timer_fixed(h, words, unit)
            .into_iter()
            .chain(blocks::chance_in_if(h, words, unit, f))
            .collect(),
    };
    for d in found {
        cx.report(d);
    }
    sig.block_timer = form;
}

/// A handler of one of the host's events as read: the end of a motion is heard
/// predicted [P2, P4]; client code hears the frame, the device and its machine's own
/// presses, and server code none of those [P6; client-team]; a Local action is
/// client code's alone [P1, D5].
fn heard(cx: &mut ItemApi<'_, '_>, h: ast::Handler<'_>, sig: &mut HandlerSig) {
    let range = sig.event_range;
    let event = sig.event.clone();
    if sig.predicted.is_none() && event == "entity.motion.ended" {
        cx.report(
            Diagnostic::error(
                "P0839",
                h.keyword().map_or(range, |k| k.range),
                format!("this compiler runs `on {event}` only as a predicted handler"),
            )
            .help("a motion predicted code started ends on both machines: `predicted on entity.motion.ended`")
            .fix(
                "Add predicted",
                TextRange::empty(h.keyword().map_or(range.start, |k| k.range.start)),
                "predicted ".to_string(),
            ),
        );
    }
    let client = cx.unit().client.is_some();
    match (client, event.as_str()) {
        (false, "frame") => cx.report(
            Diagnostic::error(
                "P0852",
                range,
                "`frame` is client code's: it runs on every machine that sees the entity",
            )
            .help("put it in a `client component`, which only changes how things look"),
        ),
        (true, "frame") => {}
        // The device the player is using changed: heard on their own machine, in the
        // frame it changed [tier 1].
        (false, "device_changed") => cx.report(
            Diagnostic::error(
                "P0852",
                range,
                "`device_changed` is client code's: it is the device of the player's own machine",
            )
            .help("put it in a `client component`, which hears it on the player's machine"),
        ),
        (true, "device_changed") => {}
        (true, "press" | "release") => client_press(cx, &event, sig),
        (true, _) => cx.report(common::local_hears(cx.prelude().words(), range, &event)),
        _ => {}
    }
    if !client
        && let Some(a) = sig
            .action
            .as_deref()
            .filter(|a| cx.cx().assets.has(a, "action_local"))
    {
        let d = common::local_action(cx.prelude().words(), range, a, &format!("on {event}"));
        cx.report(d);
    }
}

/// Client code's `on press` and `on release`: this machine's own, once per input
/// tick, predicted for no one and given no hold time [P1, D5; client-team, E2].
fn client_press(cx: &mut ItemApi<'_, '_>, event: &str, sig: &mut HandlerSig) {
    if let Some(p) = sig.predicted {
        cx.report(
            Diagnostic::error(
                "P0516",
                p,
                format!(
                    "client code's `on {event}` is this machine's own: nothing is predicted for the server"
                ),
            )
            .help("a press the server hears too is a server component's `predicted on press`"),
        );
    }
    if let Some(held) = sig.params.first() {
        cx.report(
            Diagnostic::error(
                "P0517",
                held.name_range,
                format!(
                    "client code's `on {event}` is given no `{}`: it hears the edge of this machine's input tick",
                    held.name
                ),
            )
            .help("count the frames it is held in `on frame` with `me.input.held(@…)`"),
        );
        for p in &mut sig.params {
            p.ty = Ty::Error;
        }
    }
}

/// The unit once read: a timer's `on catch_up` [B5], and a block's `use` and
/// definition, and its states [B1, B2].
fn done(cx: &mut ItemApi<'_, '_>) {
    let mut found = Vec::new();
    blocks::check_catch_up(cx.unit(), &mut found);
    if cx.unit().is_block() {
        blocks::check_block(cx.unit(), &mut found);
        blocks::check_states(cx.unit(), cx.cx().assets, &mut found);
    }
    for d in found {
        cx.report(d);
    }
}
