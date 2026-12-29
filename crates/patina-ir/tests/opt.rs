//! The optimiser (`patina_ir::opt`): each rule on hand-built PIR, and lowered code
//! run by the interpreter with the optimiser on and off, which must give the same
//! values and fail with the same reason on the same line, for every input tried.

mod support;

use crate::support::compile;
use patina_interp::world::World;
use patina_interp::{Trap, Val};
use patina_ir::{BinOp, Expr, Function, Inst, Local, Operand, SrcPos, UnOp, ValTy, opt, verify};

fn l(n: u32) -> Operand {
    Operand::Local(Local(n))
}

/// A function of `params` i64 parameters and `locals` more, with `body`, optimised
/// and verified.
fn optimised(params: usize, locals: &[ValTy], body: Vec<Inst>) -> Function {
    optimised_with(vec![ValTy::I64; params], locals, body)
}

fn optimised_with(params: Vec<ValTy>, locals: &[ValTy], body: Vec<Inst>) -> Function {
    let mut f = Function::new("t", params, vec![ValTy::I64]);
    for t in locals {
        f.local(*t);
    }
    f.body = body;
    opt::function(&mut f);
    verify::verify_function(&f, false).unwrap();
    f
}

fn fault(site: u32) -> Inst {
    Inst::Fault {
        site,
        reason: "boom".into(),
        subject: None,
        text: None,
    }
}

fn has_fault(body: &[Inst]) -> bool {
    body.iter().any(|i| match i {
        Inst::Fault { .. } => true,
        Inst::Block(b) | Inst::Loop(b) => has_fault(b),
        Inst::If {
            then, otherwise, ..
        } => has_fault(then) || has_fault(otherwise),
        _ => false,
    })
}

#[test]
fn a_check_on_a_constant_goes() {
    // `x % 2`'s zero check: `2 == 0` is false, so its fault can't happen.
    let f = optimised(
        1,
        &[ValTy::I32],
        vec![
            Inst::Set(Local(1), Expr::Un(UnOp::Eqz, ValTy::I64, Operand::I64(2))),
            Inst::If {
                cond: l(1),
                then: vec![fault(0)],
                otherwise: vec![],
            },
            Inst::Return(vec![l(0)]),
        ],
    );
    assert_eq!(f.body, vec![Inst::Return(vec![l(0)])]);
}

#[test]
fn a_check_that_fires_stays_and_ends_the_path() {
    // A zero divisor: the fault always fires, and what follows it goes.
    let f = optimised(
        1,
        &[ValTy::I32, ValTy::I64],
        vec![
            Inst::Pos(SrcPos {
                file: 0,
                line: 3,
                col: 1,
            }),
            Inst::Set(Local(1), Expr::Un(UnOp::Eqz, ValTy::I64, Operand::I64(0))),
            Inst::If {
                cond: l(1),
                then: vec![fault(7)],
                otherwise: vec![],
            },
            Inst::Set(
                Local(2),
                Expr::Bin(BinOp::DivS, ValTy::I64, l(0), Operand::I64(0)),
            ),
            Inst::Return(vec![l(2)]),
        ],
    );
    assert_eq!(
        f.body,
        vec![
            Inst::Pos(SrcPos {
                file: 0,
                line: 3,
                col: 1
            }),
            fault(7)
        ]
    );
}

#[test]
fn a_division_that_traps_is_not_folded() {
    let f = optimised(
        0,
        &[ValTy::I64],
        vec![
            Inst::Set(
                Local(0),
                Expr::Bin(
                    BinOp::DivS,
                    ValTy::I64,
                    Operand::I64(i64::MIN),
                    Operand::I64(-1),
                ),
            ),
            Inst::Return(vec![l(0)]),
        ],
    );
    assert!(matches!(
        &f.body[0],
        Inst::Set(_, Expr::Bin(BinOp::DivS, ..))
    ));
}

#[test]
fn a_float_that_would_be_a_nan_is_not_folded() {
    let inf = f64::INFINITY.to_bits();
    let mut f = Function::new("t", vec![], vec![ValTy::F64]);
    let x = f.local(ValTy::F64);
    f.body = vec![
        Inst::Set(
            x,
            Expr::Bin(BinOp::Sub, ValTy::F64, Operand::F64(inf), Operand::F64(inf)),
        ),
        Inst::Return(vec![Operand::Local(x)]),
    ];
    opt::function(&mut f);
    assert!(matches!(
        &f.body[0],
        Inst::Set(_, Expr::Bin(BinOp::Sub, ..))
    ));
}

#[test]
fn a_copy_is_not_read_through_once_its_source_changes() {
    // x = y; y = 5; return x: x is y's old value, not 5.
    let f = optimised(
        1,
        &[ValTy::I64],
        vec![
            Inst::Set(Local(1), Expr::Op(l(0))),
            Inst::Set(Local(0), Expr::Op(Operand::I64(5))),
            Inst::Return(vec![l(1)]),
        ],
    );
    assert_eq!(f.body.last(), Some(&Inst::Return(vec![l(1)])));
}

#[test]
fn a_copy_read_once_is_read_through() {
    let f = optimised(
        1,
        &[ValTy::I64, ValTy::I64],
        vec![
            Inst::Set(Local(1), Expr::Op(l(0))),
            Inst::Set(
                Local(2),
                Expr::Bin(BinOp::Add, ValTy::I64, l(1), Operand::I64(3)),
            ),
            Inst::Return(vec![l(2)]),
        ],
    );
    assert_eq!(
        f.body,
        vec![
            Inst::Set(
                Local(2),
                Expr::Bin(BinOp::Add, ValTy::I64, l(0), Operand::I64(3))
            ),
            Inst::Return(vec![l(2)]),
        ]
    );
}

#[test]
fn a_loop_does_not_see_its_first_pass_as_every_pass() {
    // i = 0; loop { if i >= 10 { leave }; i = i + 1; again }; return i
    let f = optimised(
        0,
        &[ValTy::I64, ValTy::I32],
        vec![
            Inst::Set(Local(0), Expr::Op(Operand::I64(0))),
            Inst::Block(vec![Inst::Loop(vec![
                Inst::Set(
                    Local(1),
                    Expr::Bin(BinOp::GeS, ValTy::I64, l(0), Operand::I64(10)),
                ),
                Inst::BrIf(l(1), 1),
                Inst::Set(
                    Local(0),
                    Expr::Bin(BinOp::Add, ValTy::I64, l(0), Operand::I64(1)),
                ),
                Inst::Br(0),
            ])]),
            Inst::Return(vec![l(0)]),
        ],
    );
    let Inst::Block(b) = &f.body[1] else {
        panic!("{:#?}", f.body)
    };
    let Inst::Loop(body) = &b[0] else {
        panic!("{b:#?}")
    };
    assert!(matches!(
        &body[0],
        Inst::Set(_, Expr::Bin(BinOp::GeS, _, Operand::Local(_), _))
    ));
    assert_eq!(f.body.last(), Some(&Inst::Return(vec![l(0)])));
}

#[test]
fn paths_that_meet_keep_what_both_know() {
    let both = |a: i64, b: i64| {
        optimised_with(
            vec![ValTy::I32],
            &[ValTy::I64],
            vec![
                Inst::If {
                    cond: Operand::Local(Local(0)),
                    then: vec![Inst::Set(Local(1), Expr::Op(Operand::I64(a)))],
                    otherwise: vec![Inst::Set(Local(1), Expr::Op(Operand::I64(b)))],
                },
                Inst::Return(vec![l(1)]),
            ],
        )
    };
    let same = both(4, 4);
    assert_eq!(same.body.last(), Some(&Inst::Return(vec![Operand::I64(4)])));
    let differ = both(4, 5);
    assert_eq!(differ.body.last(), Some(&Inst::Return(vec![l(1)])));
}

#[test]
fn a_branch_out_of_a_block_carries_what_it_knew() {
    // block { x = 1; br_if c 0; x = 2 }; return x: x is 1 or 2.
    let f = optimised(
        1,
        &[ValTy::I64, ValTy::I32],
        vec![
            Inst::Set(Local(2), Expr::Un(UnOp::Wrap, ValTy::I64, l(0))),
            Inst::Block(vec![
                Inst::Set(Local(1), Expr::Op(Operand::I64(1))),
                Inst::BrIf(l(2), 0),
                Inst::Set(Local(1), Expr::Op(Operand::I64(2))),
            ]),
            Inst::Return(vec![l(1)]),
        ],
    );
    assert_eq!(f.body.last(), Some(&Inst::Return(vec![l(1)])));
}

#[test]
fn an_if_on_a_constant_is_its_branch_and_branches_past_it_still_land() {
    // block { if 1 { br 1 } ; x = 9 }: the `if` goes, its `br 1` becomes `br 0`
    // (the block it left is the one around it now), and what follows goes.
    let f = optimised(
        0,
        &[ValTy::I64],
        vec![
            Inst::Set(Local(0), Expr::Op(Operand::I64(1))),
            Inst::Block(vec![
                Inst::If {
                    cond: Operand::I32(1),
                    then: vec![Inst::Br(1)],
                    otherwise: vec![],
                },
                Inst::Set(Local(0), Expr::Op(Operand::I64(9))),
            ]),
            Inst::Return(vec![l(0)]),
        ],
    );
    assert_eq!(f.body.last(), Some(&Inst::Return(vec![Operand::I64(1)])));
    assert!(!format!("{:?}", f.body).contains("I64(9)"), "{:#?}", f.body);
}

#[test]
fn a_body_too_deep_is_left_as_it_is() {
    let mut body = vec![Inst::Return(vec![Operand::I64(0)])];
    for _ in 0..opt::MAX_DEPTH + 1 {
        body = vec![Inst::Block(body)];
    }
    let mut f = Function::new("t", vec![], vec![ValTy::I64]);
    f.body = body.clone();
    opt::function(&mut f);
    assert_eq!(f.body, body);
}

#[test]
fn a_fault_in_a_check_that_can_fire_stays() {
    let f = optimised(
        1,
        &[ValTy::I32],
        vec![
            Inst::Set(Local(1), Expr::Un(UnOp::Eqz, ValTy::I64, l(0))),
            Inst::If {
                cond: l(1),
                then: vec![fault(0)],
                otherwise: vec![],
            },
            Inst::Return(vec![l(0)]),
        ],
    );
    assert!(has_fault(&f.body));
}

// ---- lowered code, run both ways ----

const SRC: &str = "actor K {
    var out = 0

    pub fn arith(a: int, b: int) -> int {
        let x = a % 2 + a div 2 + a % 7 + a div 7 + a % -3 + a div -3
        let y = 3 * a + 1 - 5
        let z = a * b + a - b
        return x + y + z
    }

    pub fn divides(a: int, b: int) -> int {
        return a div b + a % b
    }

    pub fn collatz(top: int) -> int {
        var total = 0
        for start in 1..top {
            var n = start
            while n != 1 {
                if n % 2 == 0 {
                    n = n div 2
                } else {
                    n = 3 * n + 1
                }
                total += 1
            }
        }
        return total
    }

    pub fn counted(most: int, limit: float) -> int {
        var i = 0
        var z = 0.0
        while i < most && z <= limit {
            z = z * 1.5 + 1.0
            i += 1
        }
        return i
    }

    pub fn shifts(a: int) -> int {
        var s = 0
        if a > 0 && a < 1000 {
            s = a * 4 div 4
        } else {
            s = 0 - a
        }
        let k = 16
        return s + a % k + a div k
    }

    pub fn store(a: int) {
        out = a * 2
        if a > 5 {
            out = out + 1
        }
    }
}
";

/// What a call came to: its values, or the fault and its line.
#[derive(Debug, PartialEq)]
enum End {
    Vals(Vec<i64>),
    Fault(String, u32),
    Other(String),
}

fn end(r: Result<Vec<Val>, Trap>) -> End {
    match r {
        Ok(v) => End::Vals(
            v.into_iter()
                .map(|x| match x {
                    Val::I64(n) => n,
                    Val::I32(n) => i64::from(n),
                    Val::F64(f) => f.to_bits() as i64,
                    Val::F32(f) => i64::from(f.to_bits()),
                })
                .collect(),
        ),
        Err(Trap::Fault { reason, line, .. }) => End::Fault(reason, line),
        Err(other) => End::Other(format!("{other:?}")),
    }
}

/// Inputs at the edges of the int range and a few in between.
fn edges() -> Vec<i64> {
    let mut v = vec![
        i64::MIN,
        i64::MIN + 1,
        i64::MIN / 2,
        i64::MIN / 3,
        -1000,
        -17,
        -16,
        -7,
        -3,
        -2,
        -1,
        0,
        1,
        2,
        3,
        7,
        16,
        17,
        1000,
        i64::MAX / 3,
        i64::MAX / 3 + 1,
        i64::MAX / 2,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    for _ in 0..24 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.push(seed as i64 >> (seed % 60));
    }
    v
}

fn both_ways(qualified: &str, args: &[Val]) -> (End, End) {
    let on = compile(SRC);
    let off = opt::without(|| compile(SRC));
    let mut w_on = World::new(&on);
    let mut w_off = World::new(&off);
    (
        end(w_on.call(qualified, args)),
        end(w_off.call(qualified, args)),
    )
}

#[test]
fn the_same_values_and_faults_on_and_off() {
    let on = compile(SRC);
    let off = opt::without(|| compile(SRC));
    let mut tried = 0;
    for a in edges() {
        for b in edges() {
            for name in ["K.arith", "K.divides"] {
                let args = [Val::I64(a), Val::I64(b)];
                let got = end(World::new(&on).call(name, &args));
                let want = end(World::new(&off).call(name, &args));
                assert_eq!(got, want, "{name}({a}, {b})");
                tried += 1;
            }
        }
        let args = [Val::I64(a)];
        let got = end(World::new(&on).call("K.shifts", &args));
        let want = end(World::new(&off).call("K.shifts", &args));
        assert_eq!(got, want, "K.shifts({a})");
    }
    assert!(tried > 4000);
}

#[test]
fn loops_give_the_same_answers() {
    for top in [1, 2, 10, 300] {
        let (on, off) = both_ways("K.collatz", &[Val::I64(top)]);
        assert_eq!(on, off, "collatz({top})");
    }
    assert_eq!(
        both_ways("K.collatz", &[Val::I64(10)]).0,
        End::Vals(vec![1 + 7 + 2 + 5 + 8 + 16 + 3 + 19 + 6]),
        "the sum of the Collatz steps of 1..10"
    );
    for (most, limit) in [(0, 10.0), (5, 1e9), (100, 50.0), (i64::MAX, 1e3)] {
        let args = [Val::I64(most), Val::F64(limit)];
        let (on, off) = both_ways("K.counted", &args);
        assert_eq!(on, off, "counted({most}, {limit})");
    }
}

#[test]
fn a_var_written_is_the_same() {
    for a in [-3, 0, 5, 6, i64::MAX / 2, i64::MAX] {
        let on = compile(SRC);
        let off = opt::without(|| compile(SRC));
        let mut w_on = World::new(&on);
        let mut w_off = World::new(&off);
        let r_on = end(w_on.call("K.store", &[Val::I64(a)]).map(|_| vec![]));
        let r_off = end(w_off.call("K.store", &[Val::I64(a)]).map(|_| vec![]));
        assert_eq!(r_on, r_off, "store({a})");
        if r_on == End::Vals(vec![]) {
            assert_eq!(w_on.int("K", "out"), w_off.int("K", "out"), "store({a})");
        }
    }
}

#[test]
fn the_optimiser_takes_the_constant_checks_out() {
    let on = compile(SRC);
    let off = opt::without(|| compile(SRC));
    let count = |c: &patina_interp::front::Compiled| c.pir("K.collatz").lines().count();
    assert!(
        count(&on) * 10 < count(&off) * 8,
        "the folded body is a fifth shorter at least: {} lines, {} before\n{}",
        count(&on),
        count(&off),
        on.pir("K.collatz")
    );
    // `n % 2` checks its divisor against 0 and -1 no more.
    assert!(!on.pir("K.collatz").contains("Eqz.I64 2i64"));
    assert!(!on.pir("K.collatz").contains("Eq.I64 2i64, -1i64"));
}

// ---- a constant operand picks the check (fix 3) ----

/// Every operator with a constant on either side, as a function of its own: the
/// constants at the edges, small ones, powers of two and not.
fn constants_src() -> (String, Vec<String>) {
    let ks = [
        "-9223372036854775807",
        "-4611686018427387904",
        "-7",
        "-3",
        "-2",
        "-1",
        "0",
        "1",
        "2",
        "3",
        "4",
        "7",
        "16",
        "4611686018427387904",
        "9223372036854775807",
    ];
    let mut src = String::from("actor C {\n    var out = 0\n");
    let mut names = Vec::new();
    for (i, k) in ks.iter().enumerate() {
        let forms = [
            ("add_r", format!("a + {k}")),
            ("add_l", format!("{k} + a")),
            ("sub_r", format!("a - {k}")),
            ("sub_l", format!("{k} - a")),
            ("mul_r", format!("a * {k}")),
            ("mul_l", format!("{k} * a")),
            ("div", format!("a div {k}")),
            ("rem", format!("a % {k}")),
        ];
        for (form, e) in forms {
            if k == &"0" && (form == "div" || form == "rem") {
                continue;
            }
            let name = format!("{form}_{i}");
            src.push_str(&format!(
                "    pub fn {name}(a: int) -> int {{\n        return {e}\n    }}\n"
            ));
            names.push(format!("C.{name}"));
        }
    }
    src.push_str("}\n");
    (src, names)
}

#[test]
fn every_constant_operand_gives_what_the_general_code_gives() {
    let (src, names) = constants_src();
    let on = compile(&src);
    let off = opt::without(|| compile(&src));
    let mut tried = 0;
    for name in &names {
        for a in edges() {
            let args = [Val::I64(a)];
            let got = end(World::new(&on).call(name, &args));
            let want = end(World::new(&off).call(name, &args));
            assert_eq!(got, want, "{name}({a})");
            tried += 1;
        }
    }
    assert!(tried > 5000, "{tried}");
}

#[test]
fn a_power_of_two_is_a_shift_and_a_mask() {
    let on = compile(SRC);
    let pir = on.pir("K.collatz");
    assert!(pir.contains("ShrS.I64"), "{pir}");
    assert!(pir.contains("And.I64"), "{pir}");
    assert!(!pir.contains("RemS"), "{pir}");
    assert!(!pir.contains("DivS"), "{pir}");
    // The decided examples [B8].
    let src = "actor D {\n    pub fn d(a: int) -> int { return a div 16 }\n    pub fn r(a: int) -> int { return a % 16 }\n}\n";
    let c = compile(src);
    let one = |q: &str| end(World::new(&c).call(q, &[Val::I64(-1)]));
    assert_eq!(one("D.d"), End::Vals(vec![-1]));
    assert_eq!(one("D.r"), End::Vals(vec![15]));
}

#[test]
fn a_counter_below_a_bound_is_not_checked() {
    let src = "actor W {
    pub fn below(most: int, limit: float) -> int {
        var i = 0
        var z = 0.0
        while i < most && z <= limit {
            z = z + 1.0
            i += 1
        }
        return i
    }
    pub fn up_to(most: int) -> int {
        var i = 0
        while i <= most {
            i += 1
        }
        return i
    }
}
";
    let on = compile(src);
    let off = opt::without(|| compile(src));
    // `i < most` holds where `i += 1` stands: it cannot pass the largest int.
    let below = on.pir("W.below");
    assert!(
        !below.contains("patina.host.fault") && !below.contains("Fault"),
        "{below}"
    );
    // `i <= most` does not keep it below the largest int: the check stays.
    let up_to = on.pir("W.up_to");
    assert!(
        up_to.contains("Fault") || up_to.contains("fault"),
        "{up_to}"
    );
    for (most, limit) in [(0, 5.0), (3, 1e9), (10, 4.0), (i64::MAX, 2.0)] {
        let args = [Val::I64(most), Val::F64(limit)];
        assert_eq!(
            end(World::new(&on).call("W.below", &args)),
            end(World::new(&off).call("W.below", &args)),
            "below({most}, {limit})"
        );
    }
    for most in [-1, 0, 5] {
        let args = [Val::I64(most)];
        assert_eq!(
            end(World::new(&on).call("W.up_to", &args)),
            end(World::new(&off).call("W.up_to", &args)),
            "up_to({most})"
        );
    }
}

// ---- small functions inlined (fix 4) ----

const CALLS: &str = "struct V {
    x: float
    y: float
    z: float

    fn plus(other: V) -> V {
        return V(x: x + other.x, y: y + other.y, z: z + other.z)
    }

    fn times(k: float) -> V {
        return V(x: x * k, y: y * k, z: z * k)
    }

    fn dot(other: V) -> float {
        return x * other.x + y * other.y + z * other.z
    }
}

actor S {
    var out = 0

    pub fn spring(count: int) -> int {
        var pos = V(x: 1.0, y: 0.5, z: -0.25)
        var vel = V(x: 0.0, y: 1.0, z: 0.0)
        var energy = 0.0
        for _ in 1..count {
            let acc = pos.times(-4.0).plus(vel.times(-0.1))
            vel = vel.plus(acc.times(0.001))
            pos = pos.plus(vel.times(0.001))
            energy += vel.dot(vel) + 4.0 * pos.dot(pos)
        }
        return floor(energy * 1000.0)
    }

    fn bump(a: int) -> int {
        return a + 1
    }

    fn pick(a: int) -> int {
        if a > 10 {
            return a
        }
        return 3
    }

    pub fn uses(a: int) -> int {
        let h = bump(a)
        let p = pick(h) * 1000000000000
        return h + p
    }

    fn down(a: int) -> int {
        if a <= 0 { return 0 }
        return down(a - 1) + 1
    }

    pub fn deep(a: int) -> int {
        return down(a)
    }
}
";

/// `src` compiled, and with its source functions inlined into each other.
fn inlined(
    src: &str,
) -> (
    patina_interp::front::Compiled,
    patina_interp::front::Compiled,
) {
    let plain = compile(src);
    let mut c = compile(src);
    let names: std::collections::BTreeSet<String> =
        c.bodies.iter().map(|b| b.qualified.clone()).collect();
    let changed = opt::inline(&mut c.module, &names, &names);
    assert!(changed > 0, "something was inlined");
    for f in &c.module.functions {
        verify::verify_function(f, false).unwrap_or_else(|e| panic!("{e}"));
    }
    (plain, c)
}

/// Where `bump`'s `+` and the caller's `*` after `pick` stand in [`CALLS`].
const LINE_BUMP: u32 = 36;
const LINE_PICK: u32 = 48;

fn body_of<'c>(c: &'c patina_interp::front::Compiled, name: &str) -> &'c Function {
    c.module.function(name).unwrap()
}

fn calls_in(body: &[Inst], name: &str) -> bool {
    body.iter().any(|i| match i {
        Inst::Call {
            callee: patina_ir::Callee::Func(n),
            ..
        } => n == name,
        Inst::Block(b) | Inst::Loop(b) => calls_in(b, name),
        Inst::If {
            then, otherwise, ..
        } => calls_in(then, name) || calls_in(otherwise, name),
        _ => false,
    })
}

#[test]
fn small_methods_are_inlined_and_give_the_same() {
    let (plain, c) = inlined(CALLS);
    let spring = body_of(&c, "S.spring");
    for m in ["V.plus", "V.times", "V.dot"] {
        assert!(!calls_in(&spring.body, m), "{m} is inlined");
        assert!(c.module.function(m).is_some(), "{m} stays");
    }
    for n in [1, 2, 50, 300] {
        let args = [Val::I64(n)];
        assert_eq!(
            end(World::new(&c).call("S.spring", &args)),
            end(World::new(&plain).call("S.spring", &args)),
            "spring({n})"
        );
    }
}

#[test]
fn an_inlined_call_faults_where_it_did() {
    let (plain, c) = inlined(CALLS);
    assert!(!calls_in(&body_of(&c, "S.uses").body, "S.bump"));
    assert!(!calls_in(&body_of(&c, "S.uses").body, "S.pick"));
    // The largest int: `bump` faults on its own line; 4 and 22: `pick` returns from
    // inside its `if` and from after it; 20_000_000: the caller's `*` fails on the
    // caller's line, after the inlined bodies.
    for a in [i64::MAX, 4, 22, 20_000_000, -6, i64::MAX - 1] {
        let args = [Val::I64(a)];
        let got = end(World::new(&c).call("S.uses", &args));
        let want = end(World::new(&plain).call("S.uses", &args));
        assert_eq!(got, want, "uses({a})");
        if a == i64::MAX {
            assert!(
                matches!(&got, End::Fault(_, line) if *line == LINE_BUMP),
                "{got:?}"
            );
        }
        if a == 20_000_000 {
            assert!(
                matches!(&got, End::Fault(_, line) if *line == LINE_PICK),
                "{got:?}"
            );
        }
    }
}

#[test]
fn a_recursive_function_stays_a_call() {
    let (plain, c) = inlined(CALLS);
    assert!(calls_in(&body_of(&c, "S.deep").body, "S.down"));
    assert!(calls_in(&body_of(&c, "S.down").body, "S.down"));
    assert_eq!(
        end(World::new(&c).call("S.deep", &[Val::I64(5)])),
        end(World::new(&plain).call("S.deep", &[Val::I64(5)]))
    );
}

// ---- the tidy: a trailing `br 0`, a negated comparison ----

#[test]
fn eqz_of_an_int_comparison_read_once_is_the_opposite_comparison() {
    // block { loop { c = n != 1; t = eqz c; br_if t 1; n = n - 1; br 0 } }
    let f = optimised(
        1,
        &[ValTy::I32, ValTy::I32],
        vec![
            Inst::Block(vec![Inst::Loop(vec![
                Inst::Set(
                    Local(1),
                    Expr::Bin(BinOp::Ne, ValTy::I64, l(0), Operand::I64(1)),
                ),
                Inst::Set(Local(2), Expr::Un(UnOp::Eqz, ValTy::I32, l(1))),
                Inst::BrIf(l(2), 1),
                Inst::Set(
                    Local(0),
                    Expr::Bin(BinOp::Sub, ValTy::I64, l(0), Operand::I64(1)),
                ),
                Inst::Br(0),
            ])]),
            Inst::Return(vec![l(0)]),
        ],
    );
    let text = format!("{:?}", f.body);
    assert!(text.contains("Bin(Eq, I64"), "{text}");
    assert!(!text.contains("Eqz"), "{text}");
}

#[test]
fn a_float_comparison_is_not_negated() {
    // A NaN makes `<` and `>=` both false.
    let mut f = Function::new("t", vec![ValTy::F64], vec![ValTy::I32]);
    let (c, t) = (f.local(ValTy::I32), f.local(ValTy::I32));
    f.body = vec![
        Inst::Set(c, Expr::Bin(BinOp::LtS, ValTy::F64, l(0), Operand::F64(0))),
        Inst::Set(t, Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(c))),
        Inst::Return(vec![Operand::Local(t)]),
    ];
    opt::function(&mut f);
    assert!(format!("{:?}", f.body).contains("Eqz"), "{:#?}", f.body);
}

#[test]
fn a_block_that_ends_by_leaving_itself_is_spliced() {
    // block { x = p + 1; br 0 }; return x: the `br 0` goes where the code goes.
    let f = optimised(
        1,
        &[ValTy::I64],
        vec![
            Inst::Block(vec![
                Inst::Set(
                    Local(1),
                    Expr::Bin(BinOp::Add, ValTy::I64, l(0), Operand::I64(1)),
                ),
                Inst::Br(0),
            ]),
            Inst::Return(vec![l(1)]),
        ],
    );
    assert_eq!(
        f.body,
        vec![
            Inst::Set(
                Local(1),
                Expr::Bin(BinOp::Add, ValTy::I64, l(0), Operand::I64(1))
            ),
            Inst::Return(vec![l(1)]),
        ]
    );
}

/// `opt::share_locals`: locals whose uses don't overlap get one number, a value read
/// after another was set keeps its own, and one set on two paths and read after them
/// keeps one of its own.
#[test]
fn locals_in_use_apart_share_a_number() {
    let add = |a: u32, b: u32| Expr::Bin(BinOp::Add, ValTy::I64, l(a), l(b));
    // Two parameters; 2 and 3 in use one after the other, 4 across both, 5 set in
    // each branch and read after them.
    let mut f = Function::new("t", vec![ValTy::I64; 2], vec![ValTy::I64]);
    for _ in 0..4 {
        f.local(ValTy::I64);
    }
    f.body = vec![
        Inst::Set(Local(4), add(0, 1)),
        Inst::Set(Local(2), add(0, 0)),
        Inst::Set(Local(0), add(2, 2)),
        Inst::Set(Local(3), add(1, 1)),
        Inst::Set(Local(1), add(3, 3)),
        Inst::Set(Local(0), add(0, 4)),
        Inst::If {
            cond: Operand::I32(1),
            then: vec![Inst::Set(Local(5), add(0, 0))],
            otherwise: vec![Inst::Set(Local(5), add(1, 1))],
        },
        Inst::Return(vec![l(5)]),
    ];
    opt::share_locals(&mut f);
    verify::verify_function(&f, false).unwrap();
    // The parameters, 5's, 4's, and the one 2 and 3 share.
    assert_eq!(f.locals.len(), 5, "{}", patina_ir::print::function(&f));
    let set = |k: usize| match &f.body[k] {
        Inst::Set(l, _) => *l,
        other => panic!("{other:?}"),
    };
    assert_eq!(set(1), set(3), "2 and 3 share");
    assert_ne!(set(0), set(1), "4 is in use across both");
}
