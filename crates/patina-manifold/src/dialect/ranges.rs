//! A block's properties kept in range [B2]: the checker follows each whole-number
//! property of the block a body runs for, and each whole-number local, as the
//! lowest and highest value it can hold at each point of the body, and says
//! where code could take a property past its definition's ends. A pass over a
//! checked block body, in the checker alone: nothing is emitted for it. The
//! engine's backstop stays (a property value outside the range is refused, and
//! the run fails), and this pass is meant to make it unreachable.
//!
//! - A property starts a body anywhere in its declared range.
//! - Numbers, `+`, `-`, `*`, `div`, `%`, `min`, `max`, `-x` and `random(in: a..b)`
//!   are followed; `catch_up`'s `missed` (the engine's count) is at least 0;
//!   anything else is unbounded.
//! - A comparison with a number narrows in its branches, and after an `if` whose
//!   branch always leaves, the other side's values hold.
//! - A call that can edit blocks (the body's own functions, `world.set_block`,
//!   `world.break_block`) puts every property back to its whole range: the run's
//!   own block may be one it changed. So does a loop that writes one, and a `wait`.
//! - A comparison of a property with a number its range can't hold is said at the
//!   number (`b1`); a write that a later line could take out of range is folded
//!   into it ("… and `block.stage += 1` below could go past 4."), one error a
//!   cause. Any other write that could leave the range is said at the write.

use std::collections::BTreeMap;

use patina_syntax::{SyntaxNode, TextRange};

use patina_sema::blocks::{BlockDef, PropKind};
use patina_sema::diag::Diagnostic;
use patina_sema::items::ComponentSig;
use patina_sema::thir::{BinOp, Expr, ExprKind, LocalId, Place, Stmt, UnOp, children};
use patina_sema::ty::Ty;

/// The whole numbers from `lo` to `hi`, both in; `None` at an end is unbounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Iv {
    lo: Option<i64>,
    hi: Option<i64>,
}

const ANY: Iv = Iv { lo: None, hi: None };

impl Iv {
    fn at(n: i64) -> Iv {
        Iv {
            lo: Some(n),
            hi: Some(n),
        }
    }

    fn add(self, o: Iv) -> Iv {
        let f = |a: Option<i64>, b: Option<i64>| a.zip(b).and_then(|(a, b)| a.checked_add(b));
        Iv {
            lo: f(self.lo, o.lo),
            hi: f(self.hi, o.hi),
        }
    }

    fn neg(self) -> Iv {
        Iv {
            lo: self.hi.and_then(i64::checked_neg),
            hi: self.lo.and_then(i64::checked_neg),
        }
    }

    fn mul(self, o: Iv) -> Iv {
        // Only the ends known on both sides give an answer.
        match (self.lo, self.hi, o.lo, o.hi) {
            (Some(a), Some(b), Some(c), Some(d)) => {
                let all = [
                    a.checked_mul(c),
                    a.checked_mul(d),
                    b.checked_mul(c),
                    b.checked_mul(d),
                ];
                if all.iter().any(Option::is_none) {
                    return ANY;
                }
                let all: Vec<i64> = all.into_iter().flatten().collect();
                Iv {
                    lo: all.iter().min().copied(),
                    hi: all.iter().max().copied(),
                }
            }
            _ => ANY,
        }
    }

    /// `div` by a positive number (rounding down keeps the order); anything else is
    /// unbounded.
    fn div(self, o: Iv) -> Iv {
        match (o.lo, o.hi) {
            (Some(c), Some(d)) if c == d && c > 0 => Iv {
                lo: self.lo.map(|a| a.div_euclid(c)),
                hi: self.hi.map(|b| b.div_euclid(c)),
            },
            _ => ANY,
        }
    }

    /// `%` by a positive number: from 0 to one less than it.
    fn rem(self, o: Iv) -> Iv {
        match (o.lo, o.hi) {
            (Some(c), Some(d)) if c == d && c > 0 => Iv {
                lo: Some(0),
                hi: Some(c - 1),
            },
            _ => ANY,
        }
    }

    fn min(self, o: Iv) -> Iv {
        Iv {
            lo: match (self.lo, o.lo) {
                (Some(a), Some(b)) => Some(a.min(b)),
                _ => None,
            },
            hi: match (self.hi, o.hi) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            },
        }
    }

    fn max(self, o: Iv) -> Iv {
        self.neg().min(o.neg()).neg()
    }

    /// The values in either.
    fn join(self, o: Iv) -> Iv {
        Iv {
            lo: self.lo.zip(o.lo).map(|(a, b)| a.min(b)),
            hi: self.hi.zip(o.hi).map(|(a, b)| a.max(b)),
        }
    }

    /// The values in both, or `None` when there are none.
    fn meet(self, o: Iv) -> Option<Iv> {
        let lo = match (self.lo, o.lo) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let hi = match (self.hi, o.hi) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        match (lo, hi) {
            (Some(l), Some(h)) if l > h => None,
            _ => Some(Iv { lo, hi }),
        }
    }

    /// Without `n`, which shrinks an end it stands at.
    fn without(self, n: i64) -> Option<Iv> {
        let mut out = self;
        if out.lo == Some(n) {
            out.lo = n.checked_add(1);
        }
        if out.hi == Some(n) {
            out.hi = n.checked_sub(1);
        }
        match (out.lo, out.hi) {
            (Some(l), Some(h)) if l > h => None,
            _ => Some(out),
        }
    }

    fn within(self, o: Iv) -> bool {
        let lo = match (self.lo, o.lo) {
            (_, None) => true,
            (Some(a), Some(b)) => a >= b,
            (None, Some(_)) => false,
        };
        let hi = match (self.hi, o.hi) {
            (_, None) => true,
            (Some(a), Some(b)) => a <= b,
            (None, Some(_)) => false,
        };
        lo && hi
    }
}

/// What each property (by its index in the definition) and each local can hold.
#[derive(Clone, Debug, PartialEq)]
struct State {
    props: Vec<Option<Iv>>,
    locals: BTreeMap<LocalId, Iv>,
}

impl State {
    fn join(&self, o: &State) -> State {
        State {
            props: self
                .props
                .iter()
                .zip(&o.props)
                .map(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => Some(a.join(*b)),
                    _ => None,
                })
                .collect(),
            locals: self
                .locals
                .iter()
                .filter_map(|(id, a)| o.locals.get(id).map(|b| (*id, a.join(*b))))
                .collect(),
        }
    }
}

/// A comparison of a property with a number its range can't hold.
struct Never {
    prop: usize,
    at: TextRange,
    value: i64,
    /// A write after it that could leave the range: its text, and whether past
    /// the top.
    write: Option<(String, bool)>,
}

struct Pass<'a> {
    def: &'a BlockDef,
    /// The whole range of each whole-number property.
    whole: Vec<Option<Iv>>,
    code: Option<&'a SyntaxNode>,
    /// `world.set_block`'s and `world.break_block`'s bindings: calls that can
    /// change the run's own block.
    edits: Vec<patina_host::BindingId>,
    never: Vec<Never>,
    diags: Vec<Diagnostic>,
}

/// What a block's body could do to its properties' ranges.
pub struct BodyIn<'a> {
    pub component: &'a ComponentSig,
    /// The handler's event (`catch_up`), when the body is a handler's.
    pub event: &'a str,
    pub params: &'a [LocalId],
    pub stmts: &'a [Stmt],
    /// The body's code, for the text of a line it names.
    pub code: Option<&'a SyntaxNode>,
    pub prelude: &'a patina_sema::prelude::HostPrelude,
}

pub fn check(b: &BodyIn<'_>) -> Vec<Diagnostic> {
    let Some(def) = b.component.block.as_ref().and_then(|x| x.def.as_ref()) else {
        return Vec::new();
    };
    let whole: Vec<Option<Iv>> = def
        .properties
        .iter()
        .map(|p| match p.kind {
            PropKind::Int { min, max } => Some(Iv {
                lo: Some(min),
                hi: Some(max),
            }),
            _ => None,
        })
        .collect();
    if whole.iter().all(Option::is_none) {
        return Vec::new();
    }
    let edits = b
        .prelude
        .global("world")
        .map(|w| {
            ["set_block", "break_block"]
                .iter()
                .filter_map(|n| b.prelude.member(w.result, n).map(|m| m.id))
                .collect()
        })
        .unwrap_or_default();
    let mut p = Pass {
        def,
        whole: whole.clone(),
        code: b.code,
        edits,
        never: Vec::new(),
        diags: Vec::new(),
    };
    p.find_never(b.stmts);
    let mut state = State {
        props: whole,
        locals: BTreeMap::new(),
    };
    // The engine's count of missed runs is never below 0 [B5].
    if b.event == "catch_up"
        && let Some(missed) = b.params.first()
    {
        state.locals.insert(
            *missed,
            Iv {
                lo: Some(0),
                hi: None,
            },
        );
    }
    p.block(b.stmts, Some(state));
    p.finish();
    p.diags
}

impl Pass<'_> {
    fn prop_name(&self, i: usize) -> &str {
        &self.def.properties[i].name
    }

    fn range_words(&self, i: usize) -> String {
        format!(
            "`block.{}` is `{}` ({})",
            self.prop_name(i),
            self.def.properties[i].kind.words(),
            self.def.file_name()
        )
    }

    /// Every comparison of a property with a number its range can't hold.
    fn find_never(&mut self, stmts: &[Stmt]) {
        patina_sema::thir::walk(stmts, &mut |n| {
            if let patina_sema::thir::Node::Expr(e) = n
                && let ExprKind::Binary(BinOp::Eq | BinOp::Ne, a, b) = &e.kind
            {
                let pair = match (&a.kind, const_int(b), const_int(a), &b.kind) {
                    (ExprKind::BlockProp(i), Some(n), _, _) => Some((*i, n, b.range)),
                    (_, _, Some(n), ExprKind::BlockProp(i)) => Some((*i, n, a.range)),
                    _ => None,
                };
                if let Some((i, n, at)) = pair
                    && let Some(Some(whole)) = self.whole.get(i as usize)
                    && !Iv::at(n).within(*whole)
                {
                    self.never.push(Never {
                        prop: i as usize,
                        at,
                        value: n,
                        write: None,
                    });
                }
            }
            true
        });
    }

    fn finish(&mut self) {
        for n in std::mem::take(&mut self.never) {
            let Some(whole) = self.whole[n.prop] else {
                continue;
            };
            let name = self.prop_name(n.prop).to_string();
            let mut message = format!(
                "{}, so it can never be {}",
                self.range_words(n.prop),
                n.value
            );
            if let Some((write, past_top)) = &n.write {
                let (side, end) = if *past_top {
                    ("past", whole.hi)
                } else {
                    ("below", whole.lo)
                };
                message.push_str(&format!(
                    ", and `{write}` below could go {side} {}",
                    end.unwrap_or_default()
                ));
            }
            message.push('.');
            let (help, nearest) = if whole.hi.is_some_and(|h| n.value > h) {
                (
                    format!("The last {name} is {}.", whole.hi.unwrap_or_default()),
                    whole.hi,
                )
            } else {
                (
                    format!("The first {name} is {}.", whole.lo.unwrap_or_default()),
                    whole.lo,
                )
            };
            let mut d = Diagnostic::error("P0473", n.at, message).help(help);
            if let Some(v) = nearest {
                d = d.fix(format!("Change to {v}"), n.at, v.to_string());
            }
            self.diags.push(d);
        }
    }

    /// The source text of `r`, as written.
    fn text(&self, r: TextRange) -> String {
        let Some(code) = self.code else {
            return String::new();
        };
        let mut out = String::new();
        for t in code.descendant_tokens() {
            if t.range.start >= r.start && t.range.end <= r.end {
                out.push_str(&t.text);
            }
        }
        out.trim().to_string()
    }

    /// A write that could leave property `i`'s range: folded into a comparison
    /// above it that can never hold, or said at the write.
    fn out_of_range(&mut self, i: usize, value: Iv, at: TextRange) {
        let Some(whole) = self.whole[i] else { return };
        let past_top = match (value.hi, whole.hi) {
            (None, Some(_)) => true,
            (Some(v), Some(w)) => v > w,
            _ => false,
        };
        let text = self.text(at);
        if let Some(n) = self
            .never
            .iter_mut()
            .find(|n| n.prop == i && n.write.is_none() && n.at.start < at.start)
        {
            n.write = Some((text, past_top));
            return;
        }
        let (side, end) = if past_top {
            ("past", whole.hi)
        } else {
            ("below", whole.lo)
        };
        let end = end.unwrap_or_default();
        let name = self.prop_name(i).to_string();
        let fixed = if past_top {
            format!("min(…, {end})")
        } else {
            format!("max(…, {end})")
        };
        self.diags.push(
            Diagnostic::error(
                "P0474",
                at,
                format!("`{text}` could go {side} {end}: {}.", self.range_words(i)),
            )
            .help(format!(
                "Check it first (`if block.{name} == {end} {{ return }}`), or keep it in range with `{fixed}`."
            )),
        );
    }

    /// The values `e` can take, when it is a whole number.
    fn eval(&self, e: &Expr, s: &State) -> Iv {
        match &e.kind {
            ExprKind::Int(n) => Iv::at(*n),
            ExprKind::BlockProp(i) => s.props.get(*i as usize).copied().flatten().unwrap_or(ANY),
            ExprKind::Local(id) => s.locals.get(id).copied().unwrap_or(ANY),
            ExprKind::Random { low, high } => Iv {
                lo: self.eval(low, s).lo,
                hi: self.eval(high, s).hi,
            },
            ExprKind::Unary(UnOp::Neg, x) => self.eval(x, s).neg(),
            ExprKind::Binary(op, a, b) => {
                let (x, y) = (self.eval(a, s), self.eval(b, s));
                match op {
                    BinOp::Add => x.add(y),
                    BinOp::Sub => x.add(y.neg()),
                    BinOp::Mul => x.mul(y),
                    BinOp::Div => x.div(y),
                    BinOp::Rem => x.rem(y),
                    BinOp::Min => x.min(y),
                    BinOp::Max => x.max(y),
                    _ => ANY,
                }
            }
            _ => ANY,
        }
    }

    /// The states in which `cond` holds and doesn't: `None` where it can't.
    fn narrow(&self, cond: &Expr, s: &State) -> (Option<State>, Option<State>) {
        match &cond.kind {
            ExprKind::Unary(UnOp::Not, x) => {
                let (t, f) = self.narrow(x, s);
                (f, t)
            }
            ExprKind::Binary(BinOp::And, a, b) => {
                let (ta, _) = self.narrow(a, s);
                let t = ta.and_then(|ta| self.narrow(b, &ta).0);
                (t, Some(s.clone()))
            }
            ExprKind::Binary(BinOp::Or, a, b) => {
                let (_, fa) = self.narrow(a, s);
                let f = fa.and_then(|fa| self.narrow(b, &fa).1);
                (Some(s.clone()), f)
            }
            ExprKind::Binary(
                op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge),
                a,
                b,
            ) => {
                // The thing narrowed on the left, the number on the right.
                let (thing, n, op) = match (const_int(a), const_int(b)) {
                    (_, Some(n)) => (&**a, n, *op),
                    (Some(n), _) => (
                        &**b,
                        n,
                        match op {
                            BinOp::Lt => BinOp::Gt,
                            BinOp::Le => BinOp::Ge,
                            BinOp::Gt => BinOp::Lt,
                            BinOp::Ge => BinOp::Le,
                            o => *o,
                        },
                    ),
                    _ => return (Some(s.clone()), Some(s.clone())),
                };
                let now = self.eval(thing, s);
                let upto = |h: Option<i64>| Iv { lo: None, hi: h };
                let from = |l: Option<i64>| Iv { lo: l, hi: None };
                let (yes, no) = match op {
                    BinOp::Eq => (now.meet(Iv::at(n)), now.without(n)),
                    BinOp::Ne => (now.without(n), now.meet(Iv::at(n))),
                    BinOp::Lt => (now.meet(upto(n.checked_sub(1))), now.meet(from(Some(n)))),
                    BinOp::Le => (now.meet(upto(Some(n))), now.meet(from(n.checked_add(1)))),
                    BinOp::Gt => (now.meet(from(n.checked_add(1))), now.meet(upto(Some(n)))),
                    BinOp::Ge => (now.meet(from(Some(n))), now.meet(upto(n.checked_sub(1)))),
                    _ => unreachable!("the comparisons above"),
                };
                let with = |iv: Option<Iv>| {
                    let iv = iv?;
                    let mut out = s.clone();
                    match &thing.kind {
                        ExprKind::BlockProp(i) => {
                            if let Some(p) = out.props.get_mut(*i as usize)
                                && p.is_some()
                            {
                                *p = Some(iv);
                            }
                        }
                        ExprKind::Local(id) => {
                            out.locals.insert(*id, iv);
                        }
                        _ => {}
                    }
                    Some(out)
                };
                (with(yes), with(no))
            }
            _ => (Some(s.clone()), Some(s.clone())),
        }
    }

    /// Whether `e` can change the run's own block: a call of the body's own
    /// functions (which may write its properties) or a block edit.
    fn resets(&self, e: &Expr) -> bool {
        let here = match &e.kind {
            ExprKind::Call { .. } | ExprKind::Wait(_) => true,
            ExprKind::HostCall { binding, .. } => self.edits.contains(binding),
            _ => false,
        };
        if here {
            return true;
        }
        let mut found = false;
        children(
            e,
            &mut |c| {
                if !found && self.resets(c) {
                    found = true;
                }
            },
            &mut |_| {},
        );
        found
    }

    fn reset(&self, s: &mut State) {
        s.props = self.whole.clone();
    }

    /// The statements in order, from `s` (`None`: no path reaches them). What
    /// comes out: the state after them, or `None` when every path leaves.
    fn block(&mut self, stmts: &[Stmt], mut s: Option<State>) -> Option<State> {
        for st in stmts {
            s = self.stmt(st, s?);
        }
        s
    }

    fn stmt(&mut self, st: &Stmt, mut s: State) -> Option<State> {
        match st {
            Stmt::Let { local, init, .. } => {
                if self.resets(init) {
                    self.reset(&mut s);
                }
                if init.ty == Ty::Int {
                    let v = self.eval(init, &s);
                    s.locals.insert(*local, v);
                }
                Some(s)
            }
            Stmt::Assign {
                place,
                op,
                value,
                range,
            } => {
                if self.resets(value) {
                    self.reset(&mut s);
                }
                let v = self.eval(value, &s);
                let apply = |now: Iv| match op {
                    None => v,
                    Some(BinOp::Add) => now.add(v),
                    Some(BinOp::Sub) => now.add(v.neg()),
                    Some(BinOp::Mul) => now.mul(v),
                    Some(_) => ANY,
                };
                match place {
                    Place::BlockProp(i) => {
                        let i = *i as usize;
                        if let Some(Some(whole)) = self.whole.get(i).copied() {
                            let now = s.props[i].unwrap_or(whole);
                            let new = apply(now);
                            if !new.within(whole) {
                                self.out_of_range(i, new, *range);
                            }
                            s.props[i] = Some(new.meet(whole).unwrap_or(whole));
                        }
                    }
                    Place::Local(id) => {
                        let now = s.locals.get(id).copied().unwrap_or(ANY);
                        s.locals.insert(*id, apply(now));
                    }
                    Place::Var(_) => {}
                }
                Some(s)
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                if self.resets(cond) {
                    self.reset(&mut s);
                }
                let (t, f) = self.narrow(cond, &s);
                let t = self.block(then, t);
                let f = self.block(otherwise, f);
                join(t, f)
            }
            Stmt::IfLet {
                value,
                then,
                otherwise,
                ..
            } => {
                if self.resets(value) {
                    self.reset(&mut s);
                }
                let t = self.block(then, Some(s.clone()));
                let f = self.block(otherwise, Some(s));
                join(t, f)
            }
            Stmt::Expr(e) => {
                if self.resets(e) {
                    self.reset(&mut s);
                }
                Some(s)
            }
            Stmt::Emit { .. } | Stmt::MapSet { .. } => Some(s),
            Stmt::Return { .. }
            | Stmt::Fail { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. } => None,
            Stmt::While { body, step, .. } => {
                // A loop is followed once, from no knowledge of what it writes.
                self.reset(&mut s);
                s.locals.clear();
                let _ = self.block(body, Some(s.clone()));
                let _ = self.block(step, Some(s.clone()));
                Some(s)
            }
            Stmt::For { body, .. }
            | Stmt::ForIn { body, .. }
            | Stmt::ForMap { body, .. }
            | Stmt::ForMapAt { body, .. } => {
                self.reset(&mut s);
                s.locals.clear();
                let _ = self.block(body, Some(s.clone()));
                Some(s)
            }
            Stmt::Defer { body, .. } | Stmt::Server { body, .. } => {
                let _ = self.block(body, Some(s.clone()));
                Some(s)
            }
        }
    }
}

/// A whole number written out: `5`, or `-1`.
fn const_int(e: &Expr) -> Option<i64> {
    match &e.kind {
        ExprKind::Int(n) => Some(*n),
        ExprKind::Unary(UnOp::Neg, x) => match x.kind {
            ExprKind::Int(n) => n.checked_neg(),
            _ => None,
        },
        _ => None,
    }
}

fn join(a: Option<State>, b: Option<State>) -> Option<State> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.join(&b)),
        (a, b) => a.or(b),
    }
}
