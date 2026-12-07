//! The glue the third slice added: conserved amounts (`manifold:item/amounts`), script
//! events (`messages.raise`), nested runs for calls that can fail, a run's frames saved
//! and restored, entity ops checked at the call (`entity.check-ops`), entity tags,
//! asset settings turned back into keys, and the refusals the apply pass reports
//! (`entity.take-results`), logged as script problems.

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Callee, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};
use wit_parser::Type;

use crate::codec::{self, Skips, read_varint, read_varint32};
use crate::glue::{Frame, Glue, fill};

pub const FAIL_HERE: &str = "patina.host.fail_here";
/// `fail_joined(a, a_len, b, b_len, c, c_len)`: [`FAIL_HERE`] with the three texts
/// one after another as the reason. What was refused, how, and the host's own
/// words are each kept once in the module and joined only when a run fails: one
/// sentence for every host function and every way it can refuse was most of a
/// mod's text.
pub const FAIL_JOINED: &str = "patina.host.fail_joined";

/// `fail_refused(what, what_len, reason, reason_len, words, words_len)`:
/// [`FAIL_HERE`] saying `<what>the engine refused it (<reason>)`, and after it
/// `: <words>` when the host gave words of its own. The engine's name for the
/// reason is the only text kept for each.
pub const FAIL_REFUSED: &str = "patina.host.fail_refused";

/// `refused.<n>(at, what, what_len)`: the failure of a reading the engine refused,
/// whose error (WIT type `n` of the host's description) is at `at`, said after
/// `what` ([`Glue::refuse_read`]). One for each error type a mod's readings meet.
pub const REFUSED: &str = "patina.host.refused";

/// [`FAIL_REFUSED`].
pub fn fail_refused_fn(m: &mut Module) -> Function {
    const SAYS: &str = "the engine refused it (";
    let says = Operand::Data(m.data(SAYS.as_bytes().to_vec()));
    let mut b = FnBuilder::new(FAIL_REFUSED, vec![ValTy::I32; 6], vec![]);
    let (what, wl, reason, rl, words, hl) = (
        b.param(0),
        b.param(1),
        b.param(2),
        b.param(3),
        b.param(4),
        b.param(5),
    );
    // Room for everything: the two texts given, ours, `)`, `: ` and the host's.
    let n = b.bin32(BinOp::Add, l(wl), l(rl));
    let n = b.bin32(BinOp::Add, l(n), l(hl));
    let room = b.bin32(BinOp::Add, l(n), i32c(SAYS.len() as i32 + 3));
    let buf = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(room), i32c(1)],
        &[ValTy::I32],
    )[0];
    let at = b.set(ValTy::I32, Expr::Op(l(buf)));
    let put = |b: &mut FnBuilder, src: Operand, len: Operand| {
        b.emit(Inst::Copy {
            dst: l(at),
            src,
            len: len.clone(),
        });
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), len));
    };
    put(&mut b, l(what), l(wl));
    put(&mut b, says, i32c(SAYS.len() as i32));
    put(&mut b, l(reason), l(rl));
    b.store(MemTy::U8, l(at), 0, i32c(i32::from(b')')));
    b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
    b.if_(l(hl), |b| {
        b.store(MemTy::U8, l(at), 0, i32c(i32::from(b':')));
        b.store(MemTy::U8, l(at), 1, i32c(i32::from(b' ')));
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(2)));
        put(b, l(words), l(hl));
    });
    let total = b.bin32(BinOp::Sub, l(at), l(buf));
    b.call_fn(FAIL_HERE, vec![l(buf), l(total)], &[]);
    b.ret(vec![]);
    b.finish()
}

/// [`FAIL_JOINED`].
pub fn fail_joined_fn() -> Function {
    let mut b = FnBuilder::new(FAIL_JOINED, vec![ValTy::I32; 6], vec![]);
    let (a, al, bp, bl, c, cl) = (
        b.param(0),
        b.param(1),
        b.param(2),
        b.param(3),
        b.param(4),
        b.param(5),
    );
    let ab = b.bin32(BinOp::Add, l(al), l(bl));
    let total = b.bin32(BinOp::Add, l(ab), l(cl));
    let buf = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(total), i32c(1)],
        &[ValTy::I32],
    )[0];
    b.emit(Inst::Copy {
        dst: l(buf),
        src: l(a),
        len: l(al),
    });
    let at = b.bin32(BinOp::Add, l(buf), l(al));
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(bp),
        len: l(bl),
    });
    let at = b.bin32(BinOp::Add, l(buf), l(ab));
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(c),
        len: l(cl),
    });
    b.call_fn(FAIL_HERE, vec![l(buf), l(total)], &[]);
    b.ret(vec![]);
    b.finish()
}
pub const SUBMIT_CHECKED: &str = "patina.host.submit_checked";
pub const HAS_TAG: &str = "patina.host.entity.has_tag";
/// `(handle, id, key, len) -> bool`: `tags.contains(@t)`. In a predicted run outside
/// `server { }`, `predicted.has-tag`, the presser's own body's as both machines have
/// it; anywhere else [`HAS_TAG`] [P3; tags-and-cues].
pub const TAGS_CONTAINS: &str = "patina.host.tags.contains";
/// `(handle, id, key, len, on)`: `tags.add(@t)` (`on`) or `tags.remove(@t)`,
/// `predicted.set-tag` on the presser's body; outside a press's run it fails the run
/// [P3; tags-and-cues].
pub const TAGS_SET: &str = "patina.host.tags.set";
/// `(handle, id, key, len) -> held`: `entity.input-held` [P1, D5; client-team].
pub const INPUT_HELD: &str = "patina.host.entity.input_held";
/// `(handle, id, key, len) -> (x, y, z)`: `entity.input-value` [P1, D5; client-team].
pub const INPUT_VALUE: &str = "patina.host.entity.input_value";
pub const DESPAWN: &str = "patina.host.entity.despawn";
/// `(handle, id, key, len) -> (there, value)`: `entity.stat(@s)`, the entity's final
/// value of the stat; not there where the engine gives NaN (no such stat on it, or
/// gone) [reach: bulk-14's E10].
pub const STAT: &str = "patina.host.entity.stat";
/// `damage(handle, id, amount, kind, len, has_by, by_handle, by_id)` [reach-1].
pub const DAMAGE: &str = "patina.host.entity.damage";
/// `damage_at(handle, id, amount, kind, len, has_by, by_handle, by_id, has_region,
/// region, len)`: [`DAMAGE`] given a region, an exact hit (`EntityOp::DealHit`)
/// when there is one, area damage when it is `none` [P5; owner-hits].
pub const DAMAGE_AT: &str = "patina.host.entity.damage_at";
/// `heal(handle, id, amount, has_by, by_handle, by_id)` [reach-1].
pub const HEAL: &str = "patina.host.entity.heal";
/// `apply_effect(handle, id, effect, len, has_for, for, has_by, by_handle, by_id)`
/// [reach-1].
pub const APPLY_EFFECT: &str = "patina.host.entity.apply_effect";
/// `remove_effect(handle, id, effect, len)`: every instance of the effect ended now
/// [reach: bulk-14's E9].
pub const REMOVE_EFFECT: &str = "patina.host.entity.remove_effect";
pub const EMIT: &str = "patina.host.emit";
/// `emit_with(subject, key, len, public, values, len)`: [`EMIT`] for an event that
/// carries values, as their bytes.
pub const EMIT_WITH: &str = "patina.host.emit_with";
/// `emit_sync(subject, key, len, values, len)`: `messages.emit`, a `sync` event's
/// raise sent to the players' machines that see the entity (or its owner's) [C9].
pub const EMIT_SYNC: &str = "patina.host.emit_sync";
/// `emit_summed(subject, key, len, public, args, args_len, sum)`:
/// `messages.raise-summed` on the entity [rung 13, E4].
pub const EMIT_SUMMED: &str = "patina.host.emit_summed";
pub const RUN_BEGIN: &str = "patina.host.run_begin";
pub const RUN_END: &str = "patina.host.run_end";
pub const LOG_REFUSALS: &str = "patina.host.log_refusals";

pub const AMOUNT_MINT: &str = "patina.amount.mint";
pub const AMOUNT_TAKE: &str = "patina.amount.take";
pub const AMOUNT_PUT: &str = "patina.amount.put";
/// A put into a map entry's cell [A5]: as [`AMOUNT_PUT`], in words of its own when
/// the entity has no cell left.
pub const AMOUNT_PUT_AT: &str = "patina.amount.put_at";
pub const AMOUNT_VALUE_OF: &str = "patina.amount.value_of";
pub const AMOUNT_SPLIT: &str = "patina.amount.split";
pub const AMOUNT_MERGE: &str = "patina.amount.merge";
pub const AMOUNT_BURN: &str = "patina.amount.burn";
pub const AMOUNT_HELD_VALUE: &str = "patina.amount.held_value";

/// The glue that turns an asset setting's dense id in registry `registry` back
/// into its key.
pub fn asset_key_name(registry: &str) -> String {
    format!("patina.host.asset_key.{registry}")
}

/// How an amount call says some of its errors, where the default words don't fit.
#[derive(Default)]
pub(crate) struct CallWords {
    /// For `too-many-cells`.
    pub too_many_cells: Option<&'static str>,
    /// For `not-permitted`.
    pub not_permitted: Option<&'static str>,
    /// The engine's `other("no-room")` (E2) is a status of 0, not a failure.
    pub no_room: bool,
    /// For `other`, before the engine's code.
    pub other: Option<&'static str>,
    /// For `unknown-kind`.
    pub unknown_kind: Option<&'static str>,
}

/// What an amount call gives back when it succeeds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gives {
    Nothing,
    Held,
    Value,
    /// A list (`list<held>`): where its items are, and how many (none on a
    /// failure).
    List,
}

impl Glue<'_> {
    pub(crate) fn amounts_if(&self) -> String {
        format!("manifold:item/amounts@{}", self.resolved.version)
    }

    /// A string constant: its data segment's address and its length.
    pub(crate) fn text(m: &mut Module, s: &str) -> (Operand, Operand) {
        let d = m.data(s.as_bytes().to_vec());
        (Operand::Data(d), i32c(s.len() as i32))
    }

    /// `fail_here(reason, len)`: say why the run fails, then trap. The problem's line
    /// is the statement the trap is in (the line table).
    pub fn fail_here(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:core/diagnostics@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "failing")?;
        let at = self.types.param_of(&iface, "failing", "at")?;
        let none = self.types.case(&at, "none")?;
        let mut b = FnBuilder::new(FAIL_HERE, vec![ValTy::I32, ValTy::I32], vec![]);
        let mut args = vec![l(b.param(0)), l(b.param(1)), i32c(none as i32)];
        args.extend(fill(vec![], &sig.params[args.len()..sig.params.len() - 2]));
        args.extend([i32c(0), i64c(0)]);
        self.checked(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        b.emit(Inst::Trap);
        Ok(b.finish())
    }

    /// After a host call that answers with a `result` (`ret`, written at `rp`): an
    /// error fails the run here, saying what was refused (`what`: "the message")
    /// and how, by the error's case. A case that carries the host's own words
    /// (`other(string)`, `refused(string)`) passes them on.
    ///
    /// An action the host refuses fails the run at the call (decisions, "Failure").
    pub(crate) fn refuse_unless_ok(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &Type,
        rp: Local,
        what: &str,
    ) -> Result<(), String> {
        self.refuse_unless(b, m, ret, rp, what, &[])
    }

    /// What the engine's `too-large` means where a mod reads rows: the mod has been
    /// handed all the rows a mod may have in one tick (16,384).
    pub(crate) const TOO_MUCH: &'static str = "too much asked this tick";
    /// And where it searches a region, where the engine uses the same word for
    /// three things: the tick's searches are spent (64), its rows are, or the
    /// region is wider than a search may be.
    pub(crate) const TOO_MUCH_OR_WIDE: &'static str =
        "too much asked this tick|, or too wide an area";
    /// And where it searches, on an engine that refuses the tick's limits as
    /// `other("tick-limit")` (`tick_limit_refused`): `too-large` is then the search's
    /// own, more matches than one search answers (4,096) or a region reaching past
    /// what one may (256 m).
    pub(crate) const TOO_MANY_OR_WIDE: &'static str =
        "more than 4,096 things found|, or an area reaching past 256 m";

    /// The engine's code for a sound it drops because the tick's sound budget is
    /// spent (`emit-error::other`).
    pub(crate) const RATE_LIMITED: &'static str = "rate-limited";

    /// [`Self::refuse_unless_ok`], with the answers that are not refusals: an
    /// `other(code)` whose code is one of `dropped` means the engine let the thing
    /// go by design (a sound past the tick's budget), so the call returns normally
    /// and nothing is said. Any other answer is a refusal.
    pub(crate) fn refuse_unless(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &Type,
        rp: Local,
        what: &str,
        dropped: &[&str],
    ) -> Result<(), String> {
        self.refuse_saying(b, m, ret, rp, what, dropped, &[])
    }

    /// [`Self::refuse_unless`], with this call's own words for some of the error's
    /// cases (`words`: the case, and how it is said): what `missing` means of a
    /// call through a trait is not what it means of a task.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn refuse_saying(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &Type,
        rp: Local,
        what: &str,
        dropped: &[&str],
        words: &[(&str, &str)],
    ) -> Result<(), String> {
        let (po, _, err) = self.types.result_payload(ret)?;
        let dropped: Vec<(Operand, Operand)> = dropped.iter().map(|d| Self::text(m, d)).collect();
        // What was refused is one text for this call; how is one text a reason,
        // shared by every call of the mod.
        let (what, what_len) = Self::text(m, &format!("{what}: "));
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            self.say_refused(
                b,
                m,
                err.as_ref(),
                (rp, po),
                (what, what_len),
                &dropped,
                words,
            )
        });
        Ok(())
    }

    /// [`Self::refuse_unless_ok`] for a reading: an answer with the error tag set
    /// fails the run here, saying `what` and how the engine refused it, instead of
    /// being read as an ordinary answer (no players, no hit, nothing carried). How
    /// is said by one function per error type ([`REFUSED`]`.<n>`), shared by every
    /// reading of the mod, so a reading pays a test and a call.
    pub(crate) fn refuse_read(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &Type,
        rp: Local,
        what: &str,
    ) -> Result<(), String> {
        self.refuse_read_but(b, m, ret, rp, what, &[])
    }

    /// [`Self::refuse_read`], where the error's cases `answers` are answers the
    /// reading gives on purpose (`teams.members`' `gone`: the entity is no team),
    /// read by the caller, not refusals.
    pub(crate) fn refuse_read_but(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        ret: &Type,
        rp: Local,
        what: &str,
        answers: &[&str],
    ) -> Result<(), String> {
        let (po, _, err) = self.types.result_payload(ret)?;
        let Some(err @ Type::Id(id)) = err else {
            return Err(format!("{ret:?} has no error type to refuse with"));
        };
        let name = format!("{REFUSED}.{}", id.index());
        if m.function(&name).is_none() {
            let mut h = FnBuilder::new(&name, vec![ValTy::I32; 3], vec![]);
            let (at, said, len) = (h.param(0), h.param(1), h.param(2));
            self.say_refused(&mut h, m, Some(&err), (at, 0), (l(said), l(len)), &[], &[]);
            h.ret(vec![]);
            m.functions.push(h.finish());
        }
        let (what, what_len) = Self::text(m, &format!("{what}: "));
        let failed = b.load(MemTy::U8, l(rp), 0);
        if !answers.is_empty() {
            let case = b.load(MemTy::U8, l(rp), po);
            for answer in answers {
                let k = self.types.case(&err, answer)?;
                let other = b.bin32(BinOp::Ne, l(case), i32c(k as i32));
                b.assign(
                    failed,
                    Expr::Bin(BinOp::And, ValTy::I32, l(failed), l(other)),
                );
            }
        }
        b.if_(l(failed), |b| {
            let at = b.bin32(BinOp::Add, l(rp), i32c(po as i32));
            b.call_fn(&name, vec![l(at), what, what_len], &[]);
        });
        Ok(())
    }

    /// The failure of a refused call, whose error (of type `err`) is at
    /// `at + po`: each of the error's cases said in words (`words`, ours, or the
    /// engine's name for it), after `what`. An `other(code)` whose code is one
    /// of `dropped` is let go.
    #[allow(clippy::too_many_arguments)]
    fn say_refused(
        &self,
        b: &mut FnBuilder,
        m: &mut Module,
        err: Option<&Type>,
        (at, po): (Local, u32),
        (what, what_len): (Operand, Operand),
        dropped: &[(Operand, Operand)],
        words: &[(&str, &str)],
    ) {
        let cases = match err {
            Some(e) => self.types.cases(e).unwrap_or_default(),
            None => Vec::new(),
        };
        let words_at = match err {
            Some(e) => po + self.types.variant_payload(e).unwrap_or(4),
            None => po,
        };
        let case = b.load(MemTy::U8, l(at), po);
        // Set when the answer is one the engine gives by design.
        let let_go = b.set(ValTy::I32, Expr::Op(i32c(0)));
        for (i, (name, carries)) in cases.iter().enumerate() {
            let own = words.iter().find(|(case, _)| case == name);
            // How it is said: in words of ours, or, for a reason this
            // compiler has no words for, by the engine's name for it.
            let how = match name.as_str() {
                _ if own.is_some() => own.map(|(_, how)| how.to_string()),
                "not-permitted" => Some(
                    "the mod has no permission for it (`[permissions] uses` in mod.toml)"
                        .to_string(),
                ),
                "not-declared" => {
                    Some("the mod's code did not declare that kind of access".to_string())
                }
                "outside-system" => {
                    Some("it was called outside one of the mod's server systems".to_string())
                }
                _ => None,
            };
            let is = b.bin32(BinOp::Eq, l(case), i32c(i as i32));
            let texted = carries.as_ref().is_some_and(|t| self.types.is_string(t));
            let Some(how) = how else {
                let (reason, reason_len) = Self::text(m, name);
                b.if_(l(is), |b| {
                    let (hp, hl) = if texted {
                        (
                            l(b.load(MemTy::I32, l(at), words_at)),
                            l(b.load(MemTy::I32, l(at), words_at + 4)),
                        )
                    } else {
                        (i32c(0), i32c(0))
                    };
                    if name == "other" {
                        for (code, code_len) in dropped {
                            let same = b.call_fn(
                                patina_ir::runtime::STR_EQ,
                                vec![hp.clone(), hl.clone(), code.clone(), code_len.clone()],
                                &[ValTy::I32],
                            )[0];
                            b.if_(l(same), |b| b.assign(let_go, Expr::Op(i32c(1))));
                        }
                        // Out of the `if` this case is: nothing more is said.
                        b.emit(Inst::BrIf(l(let_go), 0));
                    }
                    b.call_fn(
                        FAIL_REFUSED,
                        vec![
                            what.clone(),
                            what_len.clone(),
                            reason.clone(),
                            reason_len.clone(),
                            hp,
                            hl,
                        ],
                        &[],
                    );
                });
                continue;
            };
            if texted {
                // The host's own words after ours.
                let (how, how_len) = Self::text(m, &format!("{how}: "));
                b.if_(l(is), |b| {
                    let hp = b.load(MemTy::I32, l(at), words_at);
                    let hl = b.load(MemTy::I32, l(at), words_at + 4);
                    if name == "other" {
                        for (code, code_len) in dropped {
                            let same = b.call_fn(
                                patina_ir::runtime::STR_EQ,
                                vec![l(hp), l(hl), code.clone(), code_len.clone()],
                                &[ValTy::I32],
                            )[0];
                            b.if_(l(same), |b| b.assign(let_go, Expr::Op(i32c(1))));
                        }
                        // Out of the `if` this case is: nothing more is said.
                        b.emit(Inst::BrIf(l(let_go), 0));
                    }
                    b.call_fn(
                        FAIL_JOINED,
                        vec![
                            what.clone(),
                            what_len.clone(),
                            how.clone(),
                            how_len.clone(),
                            l(hp),
                            l(hl),
                        ],
                        &[],
                    );
                });
            } else {
                // Words in two parts (`first|more`) are kept as two texts, so
                // that two calls whose words begin alike share the beginning.
                let (how, more) = how.split_once('|').unwrap_or((how.as_str(), ""));
                let (how, how_len) = Self::text(m, how);
                let (more, more_len) = match more {
                    "" => (i32c(0), i32c(0)),
                    more => Self::text(m, more),
                };
                b.if_(l(is), |b| {
                    b.call_fn(
                        FAIL_JOINED,
                        vec![
                            what.clone(),
                            what_len.clone(),
                            how.clone(),
                            how_len.clone(),
                            more,
                            more_len,
                        ],
                        &[],
                    );
                });
            }
        }
        // A case this compiler's host description does not have.
        let (how, how_len) = Self::text(m, "the engine refused it");
        let refused = b.un(UnOp::Eqz, ValTy::I32, l(let_go));
        b.if_(l(refused), |b| {
            b.call_fn(
                FAIL_JOINED,
                vec![
                    what.clone(),
                    what_len.clone(),
                    how.clone(),
                    how_len.clone(),
                    i32c(0),
                    i32c(0),
                ],
                &[],
            );
        });
    }

    /// `submit_checked(buf, total)`: an entity op batch (`[u32 len][op]` records),
    /// checked against the world now (`entity.check-ops`): a refusal the host can
    /// foresee fails the run at the call, with its reason [A2]; otherwise it is
    /// submitted as the mod, atomically.
    pub fn submit_checked(&self, m: &mut Module) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (check, check_sig) = self.import(m, &entity_if, "check-ops")?;
        let (submit, submit_sig) = self.import(m, &entity_if, "submit")?;
        let actor = self.types.param_of(&entity_if, "submit", "actor")?;
        let mod_self = self.types.case(&actor, "mod-self")?;
        let actor_flat = self.types.flat(&actor)?;
        let mode = self.types.param_of(&entity_if, "submit", "mode")?;
        let atomic = self.types.case(&mode, "atomic")?;
        let check_ret = self.types.result_of(&entity_if, "check-ops")?;
        let (check_po, check_ok, _) = self.types.result_payload(&check_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&check_ok.ok_or("check-ops gives nothing")?)?;
        let submit_ret = self.types.result_of(&entity_if, "submit")?;
        let (malformed, mlen) = Self::text(m, "the op could not be checked");

        let mut b = FnBuilder::new(SUBMIT_CHECKED, vec![ValTy::I32, ValTy::I32], vec![]);
        let (buf, total) = (b.param(0), b.param(1));
        let rp = Self::alloc(&mut b, self.types.size(&check_ret).max(16), 8);
        let mut args = fill(vec![i32c(mod_self as i32)], &actor_flat);
        args.extend([l(buf), l(total), l(rp)]);
        self.checked_read(&check_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: check,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            b.call_fn(FAIL_HERE, vec![malformed.clone(), mlen.clone()], &[]);
        });
        let some = b.load(MemTy::U8, l(rp), check_po);
        b.if_(l(some), |b| {
            let ptr = b.load(MemTy::I32, l(rp), check_po + some_po);
            let len = b.load(MemTy::I32, l(rp), check_po + some_po + 4);
            b.call_fn(FAIL_HERE, vec![l(ptr), l(len)], &[]);
        });
        let sp = Self::alloc(&mut b, self.types.size(&submit_ret).max(16), 8);
        let mut args = fill(vec![i32c(mod_self as i32)], &actor_flat);
        args.extend([i32c(atomic as i32), l(buf), l(total), l(sp)]);
        self.checked_read(&submit_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: submit,
            args,
            results: vec![],
        });
        // What the checks could not foresee (a full queue) is a refusal too.
        self.refuse_unless_ok(&mut b, m, &submit_ret, sp, "the change was not made")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `despawn(handle, id)`: the entity op `Despawn` of the entity, checked and
    /// submitted as the mod.
    pub fn despawn(&self, op: u32, target_entity: u32) -> Function {
        let mut b = FnBuilder::new(DESPAWN, vec![ValTy::I64, ValTy::I64], vec![]);
        let handle = b.param(0);
        let buf = Self::alloc(&mut b, 32, 4);
        let p = b.bin32(BinOp::Add, l(buf), i32c(4));
        for v in [
            i64c(i64::from(op)),
            i64c(i64::from(target_entity)),
            l(handle),
        ] {
            let next = b.call_fn(codec::VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(next)));
        }
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let body = b.bin32(BinOp::Sub, l(total), i32c(4));
        b.store(MemTy::I32, l(buf), 0, l(body));
        b.call_fn(SUBMIT_CHECKED, vec![l(buf), l(total)], &[]);
        b.ret(vec![]);
        b.finish()
    }

    /// [`DAMAGE`], [`HEAL`] or [`APPLY_EFFECT`]: the gameplay pipeline's op on the
    /// entity (by its handle), with who did it (by lasting id, resolved when the op
    /// applies) and the asset's dense id (`entity.asset-id` under the op's
    /// registry), checked and submitted as the mod [reach-1]. An effect given a time
    /// is `ApplyEffectFor`, its time in ticks at the world's rate, at least one.
    /// `exact` is [`DAMAGE_AT`]: damage with a `HitRegion?` after its values, an
    /// exact hit on the region when there is one [P5; owner-hits].
    pub fn gameplay(
        &self,
        m: &mut Module,
        g: &crate::bindings::GameplayOp,
        exact: bool,
    ) -> Result<Function, String> {
        use crate::bindings::Gameplay;
        let damage = vec![
            ValTy::I64,
            ValTy::I64,
            ValTy::F64,
            ValTy::I32,
            ValTy::I32,
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
        ];
        let hit_op = match (exact, g.exact) {
            (false, _) => None,
            (true, Some(op)) => Some(op),
            (true, None) => {
                return Err("this engine deals no exact hit (`Entity.hit`): damage given a                             `region:` needs a newer engine"
                    .into());
            }
        };
        let (name, params) = match g.what {
            Gameplay::Damage if exact => (DAMAGE_AT, {
                let mut p = damage;
                p.extend([ValTy::I32, ValTy::I32, ValTy::I32]);
                p
            }),
            Gameplay::Damage => (DAMAGE, damage),
            Gameplay::Heal => (
                HEAL,
                vec![
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::F64,
                    ValTy::I32,
                    ValTy::I64,
                    ValTy::I64,
                ],
            ),
            Gameplay::Effect => (
                APPLY_EFFECT,
                vec![
                    ValTy::I64,
                    ValTy::I64,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::I32,
                    ValTy::F64,
                    ValTy::I32,
                    ValTy::I64,
                    ValTy::I64,
                ],
            ),
            Gameplay::RemoveEffect => (
                REMOVE_EFFECT,
                vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            ),
        };
        // The asset's dense id, where the op names one.
        let lookup = if g.registry.is_empty() {
            None
        } else {
            let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
            let (asset_id, id_sig) = self.import(m, &entity_if, "asset-id")?;
            let id_ret = self.types.result_of(&entity_if, "asset-id")?;
            let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
            let (some_po, _) = self
                .types
                .option_payload(&id_ok.ok_or("`entity.asset-id` gives nothing")?)?;
            let (reg, reg_len) = Self::text(m, &g.registry);
            let what = match g.what {
                Gameplay::Effect | Gameplay::RemoveEffect => "effect",
                _ => "damage type",
            };
            let lacks = Self::text(m, &format!("the game has no {what} of that key"));
            Some((
                asset_id, id_sig, id_ret, id_po, some_po, reg, reg_len, lacks, what,
            ))
        };
        let rate = match g.what {
            Gameplay::Effect => Some(self.import(m, &g.tick_rate.0, &g.tick_rate.1)?),
            _ => None,
        };
        let mut b = FnBuilder::new(name, params, vec![]);
        let (handle, by) = match g.what {
            Gameplay::Damage => (b.param(0), (b.param(5), b.param(7))),
            Gameplay::Heal => (b.param(0), (b.param(3), b.param(5))),
            Gameplay::Effect => (b.param(0), (b.param(6), b.param(8))),
            // No one is named: the by-slots are never read.
            Gameplay::RemoveEffect => (b.param(0), (b.param(0), b.param(0))),
        };
        let id = match &lookup {
            Some((asset_id, id_sig, id_ret, id_po, some_po, reg, reg_len, lacks, what)) => {
                let (key, len) = match g.what {
                    Gameplay::Effect | Gameplay::RemoveEffect => (b.param(2), b.param(3)),
                    _ => (b.param(3), b.param(4)),
                };
                let ip = Self::alloc(&mut b, self.types.size(id_ret).max(16), 8);
                let args = vec![reg.clone(), reg_len.clone(), l(key), l(len), l(ip)];
                self.checked_read(id_sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: asset_id.clone(),
                    args,
                    results: vec![],
                });
                self.refuse_unless_ok(
                    &mut b,
                    m,
                    id_ret,
                    ip,
                    &format!("the {what} was not looked up"),
                )?;
                let some = b.load(MemTy::U8, l(ip), *id_po);
                let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
                b.if_(l(none), |b| {
                    b.call_fn(FAIL_HERE, vec![lacks.0.clone(), lacks.1.clone()], &[]);
                });
                let v = b.load(MemTy::I32, l(ip), id_po + some_po);
                Some(b.un(UnOp::ExtendU, ValTy::I32, l(v)))
            }
            None => None,
        };
        // `[u32 length][postcard EntityOp]`: no field is longer than 10 bytes, and
        // an exact hit's region is its key's length and bytes after them.
        let buf = match hit_op {
            Some(_) => {
                let len = b.param(10);
                let size = b.bin32(BinOp::Add, l(len), i32c(64 + 10));
                b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![l(size), i32c(4)],
                    &[ValTy::I32],
                )[0]
            }
            None => Self::alloc(&mut b, 64, 4),
        };
        let p = b.bin32(BinOp::Add, l(buf), i32c(4));
        let varint = |b: &mut FnBuilder, v: Operand| {
            let next = b.call_fn(codec::VARINT_WRITE, vec![l(p), v], &[ValTy::I32])[0];
            b.assign(p, Expr::Op(l(next)));
        };
        let byte = |b: &mut FnBuilder, v: Operand| {
            b.store(MemTy::U8, l(p), 0, v);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        };
        let f32_ = |b: &mut FnBuilder, v: Operand| {
            let bits = b.un(UnOp::F64ToF32Bits, ValTy::F64, v);
            b.store(MemTy::I32, l(p), 0, l(bits));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(4)));
        };
        // Who did it: `Option<Target::Stable(id)>`.
        let by_field = |b: &mut FnBuilder| {
            let (has, by_id) = by;
            byte(b, l(has));
            b.if_(l(has), |b| {
                let next = b.call_fn(
                    codec::VARINT_WRITE,
                    vec![l(p), i64c(i64::from(g.target_stable))],
                    &[ValTy::I32],
                )[0];
                let next =
                    b.call_fn(codec::VARINT_WRITE, vec![l(next), l(by_id)], &[ValTy::I32])[0];
                b.assign(p, Expr::Op(l(next)));
            });
        };
        let target = |b: &mut FnBuilder| {
            varint(b, i64c(i64::from(g.target_entity)));
            varint(b, l(handle));
        };
        match g.what {
            Gameplay::Damage => {
                let amount = b.param(2);
                // An exact hit when a region is given: `DealHit`, whose first
                // field is the `DealDamage` written here.
                match hit_op {
                    Some(hit) => {
                        let has = b.param(8);
                        let op = b.set(ValTy::I64, Expr::Op(i64c(i64::from(g.op))));
                        b.if_(l(has), |b| b.assign(op, Expr::Op(i64c(i64::from(hit)))));
                        varint(&mut b, l(op));
                    }
                    None => varint(&mut b, i64c(i64::from(g.op))),
                }
                target(&mut b);
                by_field(&mut b);
                varint(&mut b, l(id.expect("a damage type")));
                f32_(&mut b, l(amount));
                // The region's key: its length, then its bytes.
                if hit_op.is_some() {
                    let (has, key, len) = (b.param(8), b.param(9), b.param(10));
                    b.if_(l(has), |b| {
                        let wide = b.un(UnOp::ExtendU, ValTy::I32, l(len));
                        let next =
                            b.call_fn(codec::VARINT_WRITE, vec![l(p), l(wide)], &[ValTy::I32])[0];
                        b.emit(Inst::Copy {
                            dst: l(next),
                            src: l(key),
                            len: l(len),
                        });
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(next), l(len)));
                    });
                }
            }
            Gameplay::Heal => {
                let amount = b.param(2);
                varint(&mut b, i64c(i64::from(g.op)));
                target(&mut b);
                by_field(&mut b);
                f32_(&mut b, l(amount));
            }
            Gameplay::Effect => {
                let (has_for, secs) = (b.param(4), b.param(5));
                let op = b.set(ValTy::I64, Expr::Op(i64c(i64::from(g.op))));
                b.if_(l(has_for), |b| {
                    b.assign(op, Expr::Op(i64c(i64::from(g.timed))))
                });
                varint(&mut b, l(op));
                target(&mut b);
                varint(&mut b, l(id.expect("an effect")));
                by_field(&mut b);
                // Level 1.
                byte(&mut b, i32c(1));
                let (rate_callee, rate_sig) = rate.expect("the tick rate");
                self.checked(&rate_sig, &[], &b)?;
                b.if_(l(has_for), |b| {
                    let r = b.call(rate_callee.clone(), vec![], &[ValTy::I32])[0];
                    let t = crate::glue::ticks(
                        b,
                        l(secs),
                        l(r),
                        crate::glue::Round::Nearest,
                        1,
                        i64::from(u32::MAX),
                    );
                    let next = b.call_fn(codec::VARINT_WRITE, vec![l(p), l(t)], &[ValTy::I32])[0];
                    b.assign(p, Expr::Op(l(next)));
                });
            }
            // `RemoveEffect { target, effect }`.
            Gameplay::RemoveEffect => {
                varint(&mut b, i64c(i64::from(g.op)));
                target(&mut b);
                varint(&mut b, l(id.expect("an effect")));
            }
        }
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let body = b.bin32(BinOp::Sub, l(total), i32c(4));
        b.store(MemTy::I32, l(buf), 0, l(body));
        b.call_fn(SUBMIT_CHECKED, vec![l(buf), l(total)], &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `has_tag(handle, id, key, len) -> bool`, the tag by its key.
    pub fn has_tag(&self, m: &mut Module, func: &(String, String)) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let ret = self.types.result_of(&func.0, &func.1)?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let (why, wlen) = Self::text(m, "the tag is not declared in this world");
        let mut b = FnBuilder::new(
            HAS_TAG,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        // The key is the engine's already (`patina_sema::items::tag_engine_key`).
        let (handle, key, len) = (b.param(0), b.param(2), b.param(3));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(key), l(len), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            b.call_fn(FAIL_HERE, vec![why.clone(), wlen.clone()], &[]);
        });
        let v = b.load(MemTy::U8, l(rp), po);
        b.ret(vec![l(v)]);
        Ok(b.finish())
    }

    /// [`TAGS_CONTAINS`], given `predicted.has-tag` (`pred`). [`HAS_TAG`] answers the
    /// server's question [P3; tags-and-cues].
    pub fn tags_contains_fn(
        &self,
        m: &mut Module,
        pred: &(String, String),
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &pred.0, &pred.1)?;
        let mut b = FnBuilder::new(
            TAGS_CONTAINS,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let (handle, id, key, len) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let server = b.call_fn(crate::predicted::SERVER_SIDE, vec![], &[ValTy::I32])[0];
        b.if_(l(server), |b| {
            let r = b.call_fn(
                HAS_TAG,
                vec![l(handle), l(id), l(key), l(len)],
                &[ValTy::I32],
            );
            b.ret(vec![l(r[0])]);
        });
        let args = vec![l(key), l(len)];
        self.checked_read(&sig, &args, &b)?;
        let r = b.call(callee, args, &[ValTy::I32]);
        b.ret(vec![l(r[0])]);
        Ok(b.finish())
    }

    /// [`TAGS_SET`], given `predicted.set-tag`. Outside a press's run there is no
    /// reaction to change a tag through, so the run fails, in words [P3;
    /// tags-and-cues].
    pub fn tags_set_fn(&self, m: &mut Module, func: &(String, String)) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let (why, wlen) = Self::text(
            m,
            "a tag is changed only by a press's predicted code, on the presser's own body, and this run isn't a press's",
        );
        let mut b = FnBuilder::new(
            TAGS_SET,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (key, len, on) = (b.param(2), b.param(3), b.param(4));
        let run = b.set(ValTy::I32, Expr::Op(Operand::Global(self.pred_global)));
        let none = b.un(UnOp::Eqz, ValTy::I32, l(run));
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![why.clone(), wlen.clone()], &[]);
        });
        let args = vec![l(key), l(len), l(on)];
        self.checked(&sig, &args, &b)?;
        b.call(callee, args, &[]);
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`INPUT_HELD`] (`value` false) or [`INPUT_VALUE`]: what the body's player
    /// holds this tick, as the server played it (in a predicted run, the presser's
    /// own body as both machines played it). A refusal (an action that is no
    /// Simulation action, an entity with no such handle) fails the run, with the
    /// engine's code [P1, D5; client-team].
    pub fn input_fn(
        &self,
        m: &mut Module,
        value: bool,
        func: &(String, String),
    ) -> Result<Function, String> {
        let (callee, sig) = self.import(m, &func.0, &func.1)?;
        let ret = self.types.result_of(&func.0, &func.1)?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let (name, results) = match value {
            false => (INPUT_HELD, vec![ValTy::I32]),
            true => (INPUT_VALUE, vec![ValTy::F64; 3]),
        };
        let mut b = FnBuilder::new(
            name,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            results,
        );
        let (handle, key, len) = (b.param(0), b.param(2), b.param(3));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(key), l(len), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the player's input was not read")?;
        if value {
            let v: Vec<Operand> = (0..3u32)
                .map(|k| {
                    let bits = b.load(MemTy::I32, l(rp), po + 4 * k);
                    l(b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits)))
                })
                .collect();
            b.ret(v);
        } else {
            let held = b.load(MemTy::U8, l(rp), po);
            b.ret(vec![l(held)]);
        }
        Ok(b.finish())
    }

    /// [`STAT`]: the stat's id by its key (`gameplay.stat-id`; a key the game has no
    /// stat of fails the run), then `gameplay.read-stats` of the one entity (its
    /// handle, eight bytes) and the one stat: one `f32`, NaN for none. A refusal
    /// fails the run with the engine's code [reach: bulk-14's E10].
    pub fn stat_fn(
        &self,
        m: &mut Module,
        id: &(String, String),
        read: &(String, String),
    ) -> Result<Function, String> {
        let (id_callee, id_sig) = self.import(m, &id.0, &id.1)?;
        let id_ret = self.types.result_of(&id.0, &id.1)?;
        let (id_po, id_ok, _) = self.types.result_payload(&id_ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&id_ok.ok_or("`gameplay.stat-id` gives nothing")?)?;
        let (read_callee, read_sig) = self.import(m, &read.0, &read.1)?;
        let read_ret = self.types.result_of(&read.0, &read.1)?;
        let (read_po, _, _) = self.types.result_payload(&read_ret)?;
        let lacks = Self::text(m, "the game has no stat of that key");
        let mut b = FnBuilder::new(
            STAT,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::F64],
        );
        let (handle, key, len) = (b.param(0), b.param(2), b.param(3));
        let ip = Self::alloc(&mut b, self.types.size(&id_ret).max(16), 8);
        let args = vec![l(key), l(len), l(ip)];
        self.checked_read(&id_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: id_callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &id_ret, ip, "the stat was not looked up")?;
        let some = b.load(MemTy::U8, l(ip), id_po);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(none), |b| {
            b.call_fn(FAIL_HERE, vec![lacks.0.clone(), lacks.1.clone()], &[]);
        });
        let stat = b.load(MemTy::I32, l(ip), id_po + some_po);
        // One handle (eight bytes, little-endian) and one stat id.
        let ents = Self::alloc(&mut b, 8, 8);
        b.store(MemTy::I64, l(ents), 0, l(handle));
        let stats = Self::alloc(&mut b, 4, 4);
        b.store(MemTy::I32, l(stats), 0, l(stat));
        let rp = Self::alloc(&mut b, self.types.size(&read_ret).max(16), 8);
        // `entities` is packed bytes (its length is eight); `stats` a list of ids.
        let args = vec![l(ents), i32c(8), l(stats), i32c(1), l(rp)];
        self.checked_read(&read_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: read_callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &read_ret, rp, "the stat was not read")?;
        // The answer's bytes: four, or none at all for an engine that answers
        // nothing for a gone entity.
        let at = b.load(MemTy::I32, l(rp), read_po);
        let n = b.load(MemTy::I32, l(rp), read_po + 4);
        let short = b.bin32(BinOp::LtU, l(n), i32c(4));
        b.if_(l(short), |b| {
            b.ret(vec![i32c(0), Operand::F64(0f64.to_bits())]);
        });
        let bits = b.load(MemTy::I32, l(at), 0);
        let v = b.un(UnOp::F32BitsToF64, ValTy::I32, l(bits));
        // NaN is the one value not equal to itself.
        let there = b.set(ValTy::I32, Expr::Bin(BinOp::Eq, ValTy::F64, l(v), l(v)));
        b.ret(vec![l(there), l(v)]);
        Ok(b.finish())
    }

    /// [`EMIT_WITH`]: `messages.raise` on the entity, with the event's values.
    pub fn emit_with(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:entity/messages@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "raise")?;
        let ret = self.types.result_of(&iface, "raise")?;
        let mut b = FnBuilder::new(
            EMIT_WITH,
            vec![
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.param(0)),
            l(b.param(1)),
            l(b.param(2)),
            l(b.param(4)),
            l(b.param(5)),
            l(b.param(3)),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the event was not raised")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`EMIT_SYNC`]: `messages.emit` of a `sync` event on the entity, by its lasting
    /// id, with the values its raise carries. A refusal (more than 4 KiB of values,
    /// an undeclared event) fails the run, with the engine's words [C9].
    pub fn emit_sync(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:entity/messages@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "emit")?;
        let ret = self.types.result_of(&iface, "emit")?;
        let mut b = FnBuilder::new(
            EMIT_SYNC,
            vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.param(0)),
            l(b.param(1)),
            l(b.param(2)),
            l(b.param(3)),
            l(b.param(4)),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(
            &mut b,
            m,
            &ret,
            rp,
            "the event was not sent to players' machines",
        )?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`EMIT_SUMMED`]: `messages.raise-summed` on the entity: a tick's raises of
    /// the event on it with equal values arrive as one, `sum` their total
    /// [rung 13, E4].
    pub fn emit_summed(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:entity/messages@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "raise-summed").map_err(|e| {
            format!("this engine has no summed raises (feature `summed_raises`): {e}")
        })?;
        let ret = self.types.result_of(&iface, "raise-summed")?;
        let mut b = FnBuilder::new(
            EMIT_SUMMED,
            vec![
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
            ],
            vec![],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.param(0)),
            l(b.param(1)),
            l(b.param(2)),
            l(b.param(4)),
            l(b.param(5)),
            l(b.param(6)),
            l(b.param(3)),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the event was not raised")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `emit(subject, key, len, public)`: `messages.raise` on the entity.
    pub fn emit(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:entity/messages@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "raise")?;
        let ret = self.types.result_of(&iface, "raise")?;
        let mut b = FnBuilder::new(
            EMIT,
            vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(b.param(0)),
            l(b.param(1)),
            l(b.param(2)),
            i32c(0),
            i32c(0),
            l(b.param(3)),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        // A raise the engine refuses fails the run here with the engine's reason
        // (an event too large, a mod over the tick's rate): none of them is let go.
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the event was not raised")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`crate::glue::emit_trait_name`]: each trait's event a component raises when
    /// it emits `event`, through `raise-trait` with the component's offer id and the
    /// trait's key, and the bytes of its values (`(subject, values, len)`), written
    /// as a component's event's are [X3; crossmod-1 E1; trait events, 2026-12-04].
    /// A raise the engine refuses fails the run, as [`Self::emit`]'s does.
    pub fn emit_trait_fn(
        &self,
        m: &mut Module,
        component: &str,
        event: &str,
        raises: &[(u64, String)],
    ) -> Result<Function, String> {
        let iface = format!("manifold:entity/messages@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "raise-trait")?;
        let ret = self.types.result_of(&iface, "raise-trait")?;
        let mut b = FnBuilder::new(
            crate::glue::emit_trait_name(component, event),
            vec![ValTy::I64, ValTy::I32, ValTy::I32],
            vec![],
        );
        let (subject, values, len) = (b.param(0), b.param(1), b.param(2));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let ev = m.data(event.as_bytes().to_vec());
        for (offer, key) in raises {
            let k = m.data(key.as_bytes().to_vec());
            let args = vec![
                l(subject),
                i64c(*offer as i64),
                Operand::Data(k),
                i32c(key.len() as i32),
                Operand::Data(ev),
                i32c(event.len() as i32),
                l(values),
                l(len),
                l(rp),
            ];
            self.checked_read(&sig, &args, &b)?;
            b.emit(Inst::Call {
                callee: callee.clone(),
                args,
                results: vec![],
            });
            self.refuse_unless_ok(&mut b, m, &ret, rp, "the trait's event was not raised")?;
        }
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// `run_begin()` and `run_end(ok)`: a nested run of the journal.
    pub fn runs(&self, m: &mut Module) -> Result<[Function; 2], String> {
        let journal = format!("manifold:core/journal@{}", self.resolved.version);
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let (rollback, _) = self.import(m, &journal, "rollback")?;
        let mut b = FnBuilder::new(RUN_BEGIN, vec![], vec![]);
        b.call(begin, vec![], &[ValTy::I32]);
        // Each run draws afresh: its draws differ from each other, and a replay
        // of it draws the same [T4].
        if let Some(g) = *self.draws.borrow() {
            b.emit(Inst::SetGlobal(g, i32c(0)));
        }
        b.ret(vec![]);
        let begin_fn = b.finish();
        let mut b = FnBuilder::new(RUN_END, vec![ValTy::I32], vec![]);
        let ok = b.param(0);
        b.if_else(
            l(ok),
            |b| {
                b.call(commit.clone(), vec![], &[ValTy::I32]);
            },
            |b| {
                b.call(rollback.clone(), vec![], &[ValTy::I32]);
            },
        );
        b.ret(vec![]);
        Ok([begin_fn, b.finish()])
    }

    /// One amount import, called with `args`; its result's error turned into a
    /// status (`not-enough` 0, `busy` 1) when `status`, anything else failing the
    /// run. Gives `[status], [value]`.
    pub(crate) fn amount_call(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        func: &str,
        args: Vec<Operand>,
        gives: Gives,
        status: bool,
    ) -> Result<Vec<Local>, String> {
        self.amount_call_with(m, b, func, args, gives, status, &CallWords::default())
    }

    /// [`Self::amount_call`], said as `words` says.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn amount_call_with(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        func: &str,
        args: Vec<Operand>,
        gives: Gives,
        status: bool,
        words: &CallWords,
    ) -> Result<Vec<Local>, String> {
        let iface = self.amounts_if();
        let (callee, sig) = self.import(m, &iface, func)?;
        let ret = self.types.result_of(&iface, func)?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err: Type = err.ok_or("an amount call without its error")?;
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = args;
        args.push(l(rp));
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let st = b.set(ValTy::I32, Expr::Op(i32c(-1)));
        let failed = b.load(MemTy::U8, l(rp), 0);
        let not_enough = self.types.case(&err, "not-enough")?;
        let busy = self.types.case(&err, "busy")?;
        let mut reasons = Vec::new();
        let texted = |name: &str| {
            self.types
                .cases(&err)
                .unwrap_or_default()
                .iter()
                .any(|(case, carries)| {
                    case == name && carries.as_ref().is_some_and(|t| self.types.is_string(t))
                })
        };
        for (name, words) in [
            ("kind-mismatch", "the amounts are of different kinds"),
            (
                "unknown-kind",
                words
                    .unknown_kind
                    .unwrap_or("this world has no such amount kind"),
            ),
            (
                "too-many-cells",
                words
                    .too_many_cells
                    .unwrap_or("the entity holds too many amounts"),
            ),
            (
                "not-permitted",
                words
                    .not_permitted
                    .unwrap_or("the mod may not change that amount"),
            ),
            ("unknown-value", "the amount was already spent"),
            ("other", words.other.unwrap_or("the amount call failed")),
        ] {
            if let Ok(c) = self.types.case(&err, name) {
                // A case that carries the engine's words (`other("unknown-target")`,
                // `not-permitted`'s): said after ours.
                let coded = texted(name);
                let words = match coded {
                    true => format!("{words}: "),
                    false => words.to_string(),
                };
                reasons.push((c, Self::text(m, &words), coded));
            }
        }
        let code_at = po + self.types.variant_payload(&err).unwrap_or(4);
        let other_text = Self::text(m, "the amount call failed");
        let busy_text = Self::text(m, "another run this tick holds that amount");
        let short_text = Self::text(m, "there is not enough of it");
        // The engine's no room for it, at the call (E2): a status of 0.
        let no_room = match words.no_room {
            true => Some((
                self.types.case(&err, "other")?,
                po + self.types.variant_payload(&err).unwrap_or(4),
                Self::text(m, "no-room"),
            )),
            false => None,
        };
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            if let Some((other, words_at, (nr, nr_len))) = &no_room {
                let is = b.bin32(BinOp::Eq, l(case), i32c(*other as i32));
                b.if_(l(is), |b| {
                    let p = b.load(MemTy::I32, l(rp), *words_at);
                    let n = b.load(MemTy::I32, l(rp), *words_at + 4);
                    let same = b.call_fn(
                        patina_ir::runtime::STR_EQ,
                        vec![l(p), l(n), nr.clone(), nr_len.clone()],
                        &[ValTy::I32],
                    )[0];
                    b.if_(l(same), |b| b.assign(st, Expr::Op(i32c(0))));
                });
            }
            if status {
                let is = b.bin32(BinOp::Eq, l(case), i32c(not_enough as i32));
                b.if_(l(is), |b| b.assign(st, Expr::Op(i32c(0))));
                let is = b.bin32(BinOp::Eq, l(case), i32c(busy as i32));
                b.if_(l(is), |b| b.assign(st, Expr::Op(i32c(1))));
            } else {
                let is = b.bin32(BinOp::Eq, l(case), i32c(not_enough as i32));
                b.if_(l(is), |b| {
                    b.call_fn(
                        FAIL_HERE,
                        vec![short_text.0.clone(), short_text.1.clone()],
                        &[],
                    );
                });
                let is = b.bin32(BinOp::Eq, l(case), i32c(busy as i32));
                b.if_(l(is), |b| {
                    b.call_fn(
                        FAIL_HERE,
                        vec![busy_text.0.clone(), busy_text.1.clone()],
                        &[],
                    );
                });
            }
            for (c, (ptr, len), coded) in &reasons {
                let mut is = b.bin32(BinOp::Eq, l(case), i32c(*c as i32));
                // Not the no room said as a status.
                if no_room.as_ref().is_some_and(|(other, ..)| other == c) {
                    let free = b.bin32(BinOp::Eq, l(st), i32c(-1));
                    is = b.bin32(BinOp::And, l(is), l(free));
                }
                b.if_(l(is), |b| {
                    if *coded {
                        let p = b.load(MemTy::I32, l(rp), code_at);
                        let n = b.load(MemTy::I32, l(rp), code_at + 4);
                        b.call_fn(
                            FAIL_JOINED,
                            vec![ptr.clone(), len.clone(), i32c(0), i32c(0), l(p), l(n)],
                            &[],
                        );
                    } else {
                        b.call_fn(FAIL_HERE, vec![ptr.clone(), len.clone()], &[]);
                    }
                });
            }
            // An error this compiler has no words for is still an error: never
            // read on as if the call had succeeded.
            let unhandled = b.bin32(BinOp::Eq, l(st), i32c(-1));
            b.if_(l(unhandled), |b| {
                b.call_fn(
                    FAIL_HERE,
                    vec![other_text.0.clone(), other_text.1.clone()],
                    &[],
                );
            });
        });
        let mut out = Vec::new();
        if status || words.no_room {
            out.push(st);
        }
        match gives {
            Gives::Nothing => {}
            Gives::Held => {
                let v = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                b.if_(l(ok), |b| {
                    let x = b.load(MemTy::I32, l(rp), po);
                    b.assign(v, Expr::Op(l(x)));
                });
                out.push(v);
            }
            Gives::Value => {
                let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
                let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                b.if_(l(ok), |b| {
                    let x = b.load(MemTy::I64, l(rp), po);
                    b.assign(v, Expr::Op(l(x)));
                });
                out.push(v);
            }
            Gives::List => {
                let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let ok = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                b.if_(l(ok), |b| {
                    let x = b.load(MemTy::I32, l(rp), po);
                    let y = b.load(MemTy::I32, l(rp), po + 4);
                    b.assign(at, Expr::Op(l(x)));
                    b.assign(n, Expr::Op(l(y)));
                });
                out.push(at);
                out.push(n);
            }
        }
        Ok(out)
    }

    /// [`AMOUNT_PUT_AT`]: put(cell…, held), the cell a map entry's.
    pub fn amount_put_at(&self, m: &mut Module) -> Result<Function, String> {
        let mut params = vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32];
        params.push(ValTy::I32);
        let mut b = FnBuilder::new(AMOUNT_PUT_AT, params, vec![]);
        let mut args = vec![l(b.param(5))];
        args.extend((0..5).map(|i| l(b.param(i))));
        // None of it: nothing to keep (see [`Self::amount_fns`]).
        let z = b.un(UnOp::Eqz, ValTy::I32, l(b.param(5)));
        b.if_(l(z), |b| b.ret(vec![]));
        let words = CallWords {
            too_many_cells: Some(
                "the entity holds as many cells as it may: each amount it holds, and each map entry's item or coins, takes one",
            ),
            ..CallWords::default()
        };
        self.amount_call_with(m, &mut b, "put", args, Gives::Nothing, false, &words)?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// The amount glue every [`patina_ir::Inst::Conserved`] lowers to.
    ///
    /// None of an amount is a held value of its own: the handle 0, which the engine
    /// never gives. The engine has no held value of nothing (it refuses to mint,
    /// take or split 0), so the glue makes it: a mint, a take or a split of 0 gives
    /// 0 without asking the engine, and a put, a merge or a burn of 0 does nothing
    /// (Q1: a split of what the run holds fails only when it asks for more).
    pub fn amount_fns(&self, m: &mut Module) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        let cell = [ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32];
        // When `v` is 0, give `then` back without asking the engine.
        let none = |b: &mut FnBuilder, param, ty: ValTy, then: Vec<Operand>| {
            let v = l(b.param(param));
            let z = b.un(UnOp::Eqz, ty, v);
            b.if_(l(z), |b| b.ret(then));
        };
        // mint(count, kind, len, reason, len) -> held
        let mut b = FnBuilder::new(
            AMOUNT_MINT,
            vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let args = vec![
            l(b.param(1)),
            l(b.param(2)),
            l(b.param(0)),
            l(b.param(3)),
            l(b.param(4)),
        ];
        none(&mut b, 0, ValTy::I64, vec![i32c(0)]);
        let r = self.amount_call(m, &mut b, "mint", args, Gives::Held, false)?;
        b.ret(vec![l(r[0])]);
        out.push(b.finish());
        // take(cell…, count) -> (status, held)
        let mut params = cell.to_vec();
        params.push(ValTy::I64);
        let mut b = FnBuilder::new(AMOUNT_TAKE, params, vec![ValTy::I32, ValTy::I32]);
        let mut args: Vec<Operand> = (0..5).map(|i| l(b.param(i))).collect();
        args.extend([i32c(1), l(b.param(5))]);
        none(&mut b, 5, ValTy::I64, vec![i32c(-1), i32c(0)]);
        let r = self.amount_call(m, &mut b, "take", args, Gives::Held, true)?;
        b.ret(vec![l(r[0]), l(r[1])]);
        out.push(b.finish());
        // put(cell…, held)
        let mut params = cell.to_vec();
        params.push(ValTy::I32);
        let mut b = FnBuilder::new(AMOUNT_PUT, params, vec![]);
        let mut args = vec![l(b.param(5))];
        args.extend((0..5).map(|i| l(b.param(i))));
        none(&mut b, 5, ValTy::I32, vec![]);
        self.amount_call(m, &mut b, "put", args, Gives::Nothing, false)?;
        b.ret(vec![]);
        out.push(b.finish());
        // value_of(cell…) -> value
        let mut b = FnBuilder::new(AMOUNT_VALUE_OF, cell.to_vec(), vec![ValTy::I64]);
        let args = (0..5).map(|i| l(b.param(i))).collect();
        let r = self.amount_call(m, &mut b, "value-of", args, Gives::Value, false)?;
        b.ret(vec![l(r[0])]);
        out.push(b.finish());
        // split(held, count) -> (status, held)
        let mut b = FnBuilder::new(
            AMOUNT_SPLIT,
            vec![ValTy::I32, ValTy::I64],
            vec![ValTy::I32, ValTy::I32],
        );
        let args = vec![l(b.param(0)), l(b.param(1))];
        none(&mut b, 1, ValTy::I64, vec![i32c(-1), i32c(0)]);
        let r = self.amount_call(m, &mut b, "split", args, Gives::Held, true)?;
        b.ret(vec![l(r[0]), l(r[1])]);
        out.push(b.finish());
        // merge(into, other)
        let mut b = FnBuilder::new(AMOUNT_MERGE, vec![ValTy::I32, ValTy::I32], vec![]);
        let args = vec![l(b.param(0)), l(b.param(1))];
        none(&mut b, 1, ValTy::I32, vec![]);
        // None of it can't take more: the value merged in has nowhere to go.
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(b.param(0)));
        let (into_none, into_none_len) = Self::text(m, "it holds none to merge into");
        b.if_(l(empty), |b| {
            b.call_fn(
                FAIL_HERE,
                vec![into_none.clone(), into_none_len.clone()],
                &[],
            );
        });
        self.amount_call(m, &mut b, "merge", args, Gives::Nothing, false)?;
        b.ret(vec![]);
        out.push(b.finish());
        // burn(held, reason, len)
        let mut b = FnBuilder::new(
            AMOUNT_BURN,
            vec![ValTy::I32, ValTy::I32, ValTy::I32],
            vec![],
        );
        let args = vec![l(b.param(0)), l(b.param(1)), l(b.param(2))];
        none(&mut b, 0, ValTy::I32, vec![]);
        self.amount_call(m, &mut b, "burn", args, Gives::Nothing, false)?;
        b.ret(vec![]);
        out.push(b.finish());
        // held_value(held) -> value
        let mut b = FnBuilder::new(AMOUNT_HELD_VALUE, vec![ValTy::I32], vec![ValTy::I64]);
        let args = vec![l(b.param(0))];
        none(&mut b, 0, ValTy::I32, vec![i64c(0)]);
        let r = self.amount_call(m, &mut b, "held-value", args, Gives::Value, false)?;
        b.ret(vec![l(r[0])]);
        out.push(b.finish());
        Ok(out)
    }

    /// `patina.frames.save(ctx) -> saved` and `restore(ctx, saved)`: every frame
    /// the run's table holds, and the table's record of what each part started
    /// from, copied out and back, so a call that fails leaves its frames as they
    /// were [A2]. The records go with the frames: a call that failed may have
    /// flushed (it called another entity), and the journal has undone that.
    pub fn frame_saves(&self, frames: &[Frame<'_>]) -> [Function; 2] {
        let sizes: Vec<u32> = frames.iter().map(|f| f.layout.size.max(8)).collect();
        let total: u32 = sizes.iter().sum();
        let (records, records_len) = crate::frames::Layout::of(frames).records();
        let mut b = FnBuilder::new(patina_ir::SAVE_FRAMES, vec![ValTy::I32], vec![ValTy::I32]);
        let ctx = b.param(0);
        let buf = Self::alloc(&mut b, (total + records_len).max(8), 8);
        let mut at = 0;
        for (c, size) in sizes.iter().enumerate() {
            let f = b.load(MemTy::I32, l(ctx), patina_ir::lower::ctx_offset(c as u16));
            let dst = b.bin32(BinOp::Add, l(buf), i32c(at as i32));
            b.if_(l(f), |b| {
                b.emit(Inst::Copy {
                    dst: l(dst),
                    src: l(f),
                    len: i32c(*size as i32),
                })
            });
            at += size;
        }
        let dst = b.bin32(BinOp::Add, l(buf), i32c(total as i32));
        let src = b.bin32(BinOp::Add, l(ctx), i32c(records as i32));
        b.emit(Inst::Copy {
            dst: l(dst),
            src: l(src),
            len: i32c(records_len as i32),
        });
        b.ret(vec![l(buf)]);
        let save = b.finish();
        let mut b = FnBuilder::new(
            patina_ir::RESTORE_FRAMES,
            vec![ValTy::I32, ValTy::I32],
            vec![],
        );
        let (ctx, buf) = (b.param(0), b.param(1));
        let mut at = 0;
        for (c, size) in sizes.iter().enumerate() {
            let f = b.load(MemTy::I32, l(ctx), patina_ir::lower::ctx_offset(c as u16));
            let src = b.bin32(BinOp::Add, l(buf), i32c(at as i32));
            b.if_(l(f), |b| {
                b.emit(Inst::Copy {
                    dst: l(f),
                    src: l(src),
                    len: i32c(*size as i32),
                })
            });
            at += size;
        }
        let src = b.bin32(BinOp::Add, l(buf), i32c(total as i32));
        let dst = b.bin32(BinOp::Add, l(ctx), i32c(records as i32));
        b.emit(Inst::Copy {
            dst: l(dst),
            src: l(src),
            len: i32c(records_len as i32),
        });
        b.ret(vec![]);
        [save, b.finish()]
    }

    /// `asset_key.<registry>(id) -> (ptr, len)`: an asset setting's dense id back
    /// to its key (`entity.asset-key`); a key this world lacks fails the run, and
    /// so does an answer the engine refuses, with its reason.
    ///
    /// The engine answers `asset-key` alike on both machines for the kinds a
    /// player's machine knows, so for those the call is made wherever the frames
    /// open. A kind only the server knows (`server_only`) would fail a predicted
    /// run asked outside `server { }`, on both machines: there the call is not
    /// made and the setting keeps its declared default, which no code can read
    /// (the checker refuses it); the frames' settings are decoded again when the
    /// block opens (`frames::BLOCK_OPEN`).
    pub fn asset_key(
        &self,
        m: &mut Module,
        registry: &str,
        server_only: bool,
    ) -> Result<Function, String> {
        let entity_if = format!("manifold:entity/entity@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &entity_if, "asset-key")?;
        let ret = self.types.result_of(&entity_if, "asset-key")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (some_po, _) = self
            .types
            .option_payload(&ok.ok_or("asset-key gives nothing")?)?;
        let (reg, reg_len) = Self::text(m, registry);
        let (why, wlen) = Self::text(m, "an asset setting names an asset this world lacks");
        let mut b = FnBuilder::new(
            asset_key_name(registry),
            vec![ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let (ptr, len) = (
            b.set(ValTy::I32, Expr::Op(i32c(0))),
            b.set(ValTy::I32, Expr::Op(i32c(0))),
        );
        // The answer goes in the module's one answer area, read at once (criterion 4's
        // C05: a place from the call's heap cost each key an allocation).
        let area = Self::answer_area(m, self.types.size(&ret).max(16));
        let rp = b.set(ValTy::I32, Expr::Op(area));
        let args = vec![reg, reg_len, l(b.param(0)), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        let ask = if server_only {
            b.call_fn(crate::predicted::SERVER_SIDE, vec![], &[ValTy::I32])[0]
        } else {
            b.set(ValTy::I32, Expr::Op(i32c(1)))
        };
        let mut refusal = Ok(());
        b.if_(l(ask), |b| {
            b.emit(Inst::Call {
                callee,
                args,
                results: vec![],
            });
            refusal = self.refuse_unless_ok(b, m, &ret, rp, "an asset setting's key was not read");
            // A key the host doesn't have fails the run.
            let some = b.load(MemTy::U8, l(rp), po);
            let none = b.un(UnOp::Eqz, ValTy::I32, l(some));
            b.if_(l(none), |b| {
                b.call_fn(FAIL_HERE, vec![why.clone(), wlen.clone()], &[]);
            });
            let p = b.load(MemTy::I32, l(rp), po + some_po);
            let n = b.load(MemTy::I32, l(rp), po + some_po + 4);
            b.assign(ptr, Expr::Op(l(p)));
            b.assign(len, Expr::Op(l(n)));
        });
        refusal?;
        b.ret(vec![l(ptr), l(len)]);
        Ok(b.finish())
    }

    /// `log_refusals()`: the mod's entity batches the apply pass refused
    /// (`entity.take-results`), each logged as a warning in the script feed: what
    /// the call could not foresee (the target went away first) still reaches the
    /// creator.
    pub fn log_refusals(&self, m: &mut Module) -> Result<Vec<Function>, String> {
        let v = &self.resolved.version;
        let entity_if = format!("manifold:entity/entity@{v}");
        let diag = format!("manifold:core/diagnostics@{v}");
        let (take, take_sig) = self.import(m, &entity_if, "take-results")?;
        let (log, log_sig) = self.import(m, &diag, "log")?;
        let level = self.types.param_of(&diag, "log", "level")?;
        let warn = self.types.case(&level, "warn")?;
        let at = self.types.param_of(&diag, "log", "at")?;
        let none = self.types.case(&at, "none")?;
        let schemas = &self.bundle.schemas;
        let rejected = schemas.variant("EntityBatchOutcome", "Rejected")?.clone();
        let reasons = schemas.variants("EntityReject")?;
        let mut texts = Vec::new();
        for r in &reasons {
            texts.push((
                r.index,
                Self::text(
                    m,
                    &format!(
                        "an entity op this mod queued was refused when it applied: {}",
                        r.name
                    ),
                ),
            ));
        }
        let mut b = FnBuilder::new(LOG_REFUSALS, vec![], vec![]);
        let te = Self::alloc(&mut b, 8, 4);
        self.checked(&take_sig, &[l(te)], &b)?;
        b.emit(Inst::Call {
            callee: take,
            args: vec![l(te)],
            results: vec![],
        });
        let ptr = b.load(MemTy::I32, l(te), 0);
        let len = b.load(MemTy::I32, l(te), 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(len));
        b.if_(l(empty), |b| b.ret(vec![]));
        let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
        let count = read_varint32(&mut b, p);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut skips = Skips::new(schemas);
        let fields = schemas.fields("EntityBatchResult")?.to_vec();
        let mut failure = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(count));
            b.emit(Inst::BrIf(l(done), 1));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            for f in &fields {
                if f.name != "outcome" {
                    skips.skip(b, &f.ty, p);
                    continue;
                }
                let at = b.set(ValTy::I32, Expr::Op(l(p)));
                let d = read_varint32(b, p);
                let is = b.bin32(BinOp::Eq, l(d), i32c(rejected.index as i32));
                b.if_else(
                    l(is),
                    |b| {
                        // `Rejected { op: u16, reason }`.
                        read_varint(b, p);
                        let rat = b.set(ValTy::I32, Expr::Op(l(p)));
                        let rd = read_varint32(b, p);
                        for (index, (tp, tl)) in &texts {
                            let is = b.bin32(BinOp::Eq, l(rd), i32c(*index as i32));
                            let mut args = vec![i32c(warn as i32), tp.clone(), tl.clone()];
                            args.push(i32c(none as i32));
                            let rest = log_sig.params.len().saturating_sub(args.len());
                            args.extend(log_sig.params[args.len()..args.len() + rest].iter().map(
                                |t| match t {
                                    ValTy::I64 => i64c(0),
                                    _ => i32c(0),
                                },
                            ));
                            if let Err(e) = self.checked(&log_sig, &args, b) {
                                failure = Err(e);
                            }
                            b.if_(l(is), |b| {
                                b.emit(Inst::Call {
                                    callee: log.clone(),
                                    args,
                                    results: vec![],
                                });
                            });
                        }
                        let r = b.call_fn(
                            &codec::skip_name("EntityReject"),
                            vec![l(rat)],
                            &[ValTy::I32],
                        );
                        b.assign(p, Expr::Op(l(r[0])));
                    },
                    |b| {
                        let r = b.call_fn(
                            &codec::skip_name("EntityBatchOutcome"),
                            vec![l(at)],
                            &[ValTy::I32],
                        );
                        b.assign(p, Expr::Op(l(r[0])));
                    },
                );
                skips.wanted.insert("EntityReject".into());
                skips.wanted.insert("EntityBatchOutcome".into());
            }
            b.emit(Inst::Br(0));
        });
        failure?;
        b.ret(vec![]);
        let mut out = vec![b.finish()];
        out.extend(skips.finish()?);
        Ok(out)
    }
}

/// `Callee::Func(name)` for a glue function.
pub fn call(name: &str, args: Vec<Operand>, results: Vec<Local>) -> Inst {
    Inst::Call {
        callee: Callee::Func(name.into()),
        args,
        results,
    }
}
