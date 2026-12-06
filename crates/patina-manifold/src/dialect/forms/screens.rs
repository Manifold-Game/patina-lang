//! `player.open_screen(@game:auction, on: house)`: a screen opened, and what it is
//! about [C5, P6; items-screens-1].

use patina_sema::Diagnostic;
use patina_sema::dialect::{BodyApi, HostCall, HostFormCall};
use patina_sema::kinds::KindClass;
use patina_sema::prelude::HostMember;
use patina_sema::thir::{Expr, ExprKind};
use patina_sema::ty::Ty;
use patina_syntax::ast::{self, ExprKind as AK};
use patina_syntax::{SyntaxKind, TextRange};

use super::diag;

/// What a screen is about, as the call that opens it passes it after its arguments:
/// the place of its document's subject in this list [C5; items-screens-1].
pub const SCREEN_SUBJECTS: &[&str] = &["me", "world", "realm", "experience", "entity", "team"];

/// `open_screen(@game:auction, on: house)` [C5, P6; items-screens-1]: the screen
/// is written out (P0870), so what it is about is known from its document; a
/// screen about an entity takes it `on:` (P0866), any other refuses `on:`
/// (P0867); a team's screen opens on the team (P0868, and never from client
/// code); a block's is not opened from scripts yet (P0869). The call carries the
/// subject's place in [`SCREEN_SUBJECTS`] after its arguments.
#[inline(never)]
pub(super) fn screen_open(api: &mut BodyApi<'_>, call: HostFormCall<'_>) -> Expr {
    let HostFormCall {
        receiver,
        member,
        args,
        form,
    } = call;
    let range = form.range;
    let (params, defaults) = HostCall::params_of(&member);
    let key = args
        .first()
        .and_then(|a| a.value())
        .and_then(|v| match v.kind() {
            AK::Literal(t) if t.kind == SyntaxKind::Asset => {
                Some((t.text.trim_start_matches('@').to_string(), t.range))
            }
            _ => None,
        });
    // A screen about a block, opened for a player from that block's own code
    // `on: block`: the prelude's `open_block_screen` [screens-text-1].
    if let Some(hidden) = block_screen(api, &key, &member, args) {
        let (params, defaults) = HostCall::params_of(&hidden);
        let checked = api.args(&hidden.name, &params, &defaults, args, range);
        let f = HostCall::bare(Box::new(hidden));
        return api.host_call(receiver, form, f, checked);
    }
    let checked = api.args(&member.name, &params, &defaults, args, range);
    let Some((key, at)) = key else {
        let at = args
            .first()
            .and_then(|a| a.value())
            .map_or(range, |v| v.range());
        api.report(diag(|| {
            Diagnostic::error(
                "P0870",
                at,
                "the screen opened is written out (`@game:auction`), so what it is about is known",
            )
        }));
        return Expr::error(range);
    };
    // An unknown screen: its argument's own check says so.
    let subject = SCREEN_SUBJECTS
        .iter()
        .chain(std::iter::once(&"block"))
        .find(|s| api.assets().has(&format!("{key}#{s}"), "screen_subject"))
        .copied();
    let Some(subject) = subject else {
        return Expr::error(range);
    };
    let on_given = args
        .iter()
        .any(|a| a.label().is_some_and(|t| t.text == "on"));
    let on_team = member.target.as_deref() == Some("guest:screen.open_team");
    let client = api.unit().client.is_some();
    let refusal: Option<(&'static str, String, Option<String>)> = match subject {
        "block" if client => Some((
            "P0869",
            format!("`@{key}` is about a block: client code doesn't open one"),
            None,
        )),
        "block" => Some((
            "P0869",
            format!(
                "`@{key}` is about a block: it opens for one player from that block's own code, `on: block`"
            ),
            Some(format!(
                "`player.open_screen(@{key}, on: block)` in the block's `on use` or another of its handlers"
            )),
        )),
        "entity" if !on_given => Some((
            "P0866",
            format!("`@{key}` is about an entity: open it `on:` the one it shows"),
            Some(format!("`{}(@{key}, on: thing)`", member.name)),
        )),
        "entity" => None,
        "team" if client => Some((
            "P0868",
            format!("`@{key}` is about a team: client code doesn't open one"),
            None,
        )),
        "team" if !on_team => Some((
            "P0868",
            format!("`@{key}` is about a team: open it on the team"),
            Some(format!(
                "`team.open_screen(@{key})` opens it for each of its players"
            )),
        )),
        _ if on_given => Some((
            "P0867",
            format!("`@{key}` is about the {subject}, not an entity: it takes no `on:`"),
            None,
        )),
        _ => None,
    };
    if let Some((code, words, help)) = refusal {
        api.report(diag(|| {
            let d = Diagnostic::error(code, at, words);
            match help {
                Some(h) => d.help(h),
                None => d,
            }
        }));
        return Expr::error(range);
    }
    if subject == "entity" {
        // Client code opens a screen about an entity with what this machine has:
        // never one that shows a `sync(viewers)` var, which only the players the
        // server opened a screen for have [P6; the owner's decision, 2026-12-05].
        if client && let Some((comp, var)) = screen_shows_viewers(api, &key) {
            api.report(diag(|| {
                Diagnostic::error(
                    "P0891",
                    at,
                    format!(
                        "`@{key}` shows `{comp}.{var}`, which is `sync(viewers)`: only the players the server opened a screen for have it, so client code doesn't open this screen"
                    ),
                )
                .help(format!(
                    "open it from server code: send a request whose handler calls `player.open_screen(@{key}, on: …)`"
                ))
            }));
            return Expr::error(range);
        }
        // `on:` carries what the screen needs, as a parameter's `with` asks [C5].
        if let Some(on) = checked.get(1) {
            on_carries(api, &key, on);
        }
    }
    let place = SCREEN_SUBJECTS
        .iter()
        .position(|s| *s == subject)
        .unwrap_or(0);
    let mut checked = checked;
    checked.push(Expr {
        kind: ExprKind::Int(place as i64),
        ty: Ty::Int,
        range: at,
    });
    let f = HostCall::bare(member);
    api.host_call(receiver, form, f, checked)
}

/// The mod's component (own or a dependency's, by the name the mod holds it under)
/// whose engine key is `key` (`game:auction_house`).
fn component_keyed(api: &BodyApi<'_>, key: &str) -> Option<String> {
    let prelude = api.prelude();
    let own = prelude.key_ns(&prelude.module);
    api.units()
        .iter()
        .filter(|c| c.is_attached() && c.foreign.is_none())
        .find(|c| format!("{own}:{}", patina_sema::items::snake(&c.name)) == key)
        .map(|c| c.name.clone())
        .or_else(|| {
            prelude
                .dep_components
                .iter()
                .find(|(m, n, _)| {
                    format!("{}:{}", prelude.key_ns(m), patina_sema::items::snake(n)) == key
                })
                .map(|(_, _, held)| held.clone())
        })
}

/// The first `sync(viewers)` var screen `key` shows, by its component's name and
/// the var's: what the build read of the screen's bindings (its own screens' and
/// its dependencies'), against the mod's own components and the vars its
/// dependencies' surfaces mark [P6; A5].
fn screen_shows_viewers(api: &BodyApi<'_>, key: &str) -> Option<(String, String)> {
    let prefix = format!("{key}#");
    let mut paths: Vec<&str> = api
        .assets()
        .iter()
        .filter(|(_, kind)| *kind == "screen_bind")
        .filter_map(|(k, _)| k.strip_prefix(prefix.as_str()))
        .collect();
    paths.sort_unstable();
    paths.into_iter().find_map(|path| {
        // A list source (`all(game:score, …)`) shows no var of its own.
        if path.starts_with("all(") || path.starts_with("members(") {
            return None;
        }
        let bound = path.rsplit('/').next().unwrap_or(path);
        let mut chain = bound.split('.');
        let comp_key = chain.next()?;
        if let Some(var) = bound.split('.').nth(1)
            && api
                .prelude()
                .dep_viewers
                .contains(&format!("{comp_key}.{var}"))
        {
            return Some((comp_key.to_string(), var.to_string()));
        }
        let comp = component_keyed(api, comp_key)?;
        let var = chain.next()?;
        let c = api
            .units()
            .iter()
            .find(|c| c.is_attached() && c.foreign.is_none() && c.name == comp)?;
        let (_, v) = c.var(var)?;
        (v.audience == patina_sema::items::Audience::Viewers).then(|| (comp, var.to_string()))
    })
}

/// `open_screen(@key, on: x)`: `x` carries the component the screen's document
/// says it is about (`subject: Entity(with: "game:stall")`), as a parameter's
/// `with` asks: P0212 where it is known not to [C5].
fn on_carries(api: &mut BodyApi<'_>, key: &str, on: &Expr) {
    let prefix = format!("{key}#");
    let Some(with) = api
        .assets()
        .iter()
        .filter(|(_, kind)| *kind == "screen_with")
        .find_map(|(k, _)| k.strip_prefix(prefix.as_str()))
        .map(str::to_string)
    else {
        return;
    };
    let Some(comp) = component_keyed(api, &with) else {
        return;
    };
    let on = match &on.kind {
        ExprKind::Some(x) => x.as_ref(),
        _ => on,
    };
    let needs = format!("`@{key}` is about an entity with a {comp}");
    api.must_carry(on, &comp, needs);
}

/// The prelude's `Player.open_block_screen`, when this is `player.open_screen(@s,
/// on: block)` in a block's own server code and `@s` is about a block
/// [screens-text-1]. Anything else about a block is P0869 in [`screen_open`].
fn block_screen(
    api: &BodyApi<'_>,
    key: &Option<(String, TextRange)>,
    member: &HostMember,
    args: &[ast::Arg<'_>],
) -> Option<HostMember> {
    let (key, _) = key.as_ref()?;
    let about_block = api.assets().has(&format!("{key}#block"), "screen_subject");
    let on_block = args
        .iter()
        .find(|a| a.label().is_some_and(|t| t.text == "on"))
        .and_then(|a| a.value())
        .is_some_and(|v| matches!(v.kind(), AK::Name(t) if t.text == "block"));
    let here = api.unit().is(KindClass::PerHandle) && api.unit().client.is_none();
    (about_block && on_block && here && member.target.as_deref() == Some("guest:screen.open"))
        .then(|| {
            api.prelude()
                .member(api.prelude().narrowed(), "open_block_screen")
                .cloned()
        })
        .flatten()
}
