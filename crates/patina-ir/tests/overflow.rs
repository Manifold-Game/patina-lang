//! Integer overflow fails the run (decisions, "Types and values"): the lowered
//! handler is run by a small PIR evaluator with wasm's semantics, over operands put in
//! its state frame, at the edges of the int range.

use patina_ir::lower::lower_handler;
use patina_ir::{BinOp, Expr, Function, Inst, MemTy, Operand, UnOp, ValTy, frame};
use patina_sema::{Assets, HostPrelude, ItemCx, check_handler, file_items};
use patina_syntax::{LineIndex, ast, parse_file};

fn prelude() -> HostPrelude {
    patina_sema::prelude::read(
        "host event use(user: Entity)\n",
        &patina_manifold::bindings::surface(),
    )
    .0
}

/// How a run ended.
#[derive(Debug, PartialEq)]
enum End {
    /// It returned; the state's `r`.
    Value(i64),
    /// A fault, with its reason and line.
    Fault(String, u32),
    /// A trap the code did not foresee (wasm's own).
    Trap,
}

enum Flow {
    Normal,
    Br(u32),
    Return,
    Fault(String, u32),
    Trap,
}

struct Machine<'a> {
    f: &'a Function,
    locals: Vec<i64>,
    mem: Vec<u8>,
    line: u32,
}

impl Machine<'_> {
    fn op(&self, o: &Operand) -> i64 {
        match o {
            Operand::Local(l) => self.locals[l.0 as usize],
            Operand::I32(n) => i64::from(*n),
            Operand::I64(n) => *n,
            other => panic!("unsupported operand {other:?}"),
        }
    }

    fn bin(op: BinOp, ty: ValTy, a: i64, b: i64) -> Option<i64> {
        let b32 = |x: bool| Some(i64::from(x));
        Some(match ty {
            ValTy::I64 => match op {
                BinOp::Add => a.wrapping_add(b),
                BinOp::Sub => a.wrapping_sub(b),
                BinOp::Mul => a.wrapping_mul(b),
                BinOp::DivS => {
                    if b == 0 || (a == i64::MIN && b == -1) {
                        return None;
                    }
                    a / b
                }
                BinOp::RemS => {
                    if b == 0 {
                        return None;
                    }
                    a.wrapping_rem(b)
                }
                BinOp::And => a & b,
                BinOp::Or => a | b,
                BinOp::Xor => a ^ b,
                BinOp::Shl => a.wrapping_shl(b as u32),
                BinOp::ShrS => a.wrapping_shr(b as u32),
                BinOp::ShrU => ((a as u64).wrapping_shr(b as u32)) as i64,
                BinOp::Eq => return b32(a == b),
                BinOp::Ne => return b32(a != b),
                BinOp::LtS => return b32(a < b),
                BinOp::LeS => return b32(a <= b),
                BinOp::GtS => return b32(a > b),
                BinOp::GeS => return b32(a >= b),
                other => panic!("unsupported {other:?}"),
            },
            ValTy::I32 => {
                let (a, b) = (a as i32, b as i32);
                i64::from(match op {
                    BinOp::Add => a.wrapping_add(b),
                    BinOp::Sub => a.wrapping_sub(b),
                    BinOp::And => a & b,
                    BinOp::Or => a | b,
                    BinOp::Eq => return b32(a == b),
                    BinOp::Ne => return b32(a != b),
                    BinOp::LtS => return b32(a < b),
                    BinOp::GeS => return b32(a >= b),
                    other => panic!("unsupported {other:?}"),
                })
            }
            other => panic!("unsupported {other:?}"),
        })
    }

    fn expr(&mut self, e: &Expr) -> Option<i64> {
        Some(match e {
            Expr::Op(o) => self.op(o),
            Expr::Bin(op, ty, a, b) => return Self::bin(*op, *ty, self.op(a), self.op(b)),
            Expr::Un(op, ty, a) => {
                let a = self.op(a);
                match (op, ty) {
                    (UnOp::Eqz, ValTy::I64) => i64::from(a == 0),
                    (UnOp::Eqz, ValTy::I32) => i64::from(a as i32 == 0),
                    (UnOp::Wrap, _) => i64::from(a as i32),
                    (UnOp::ExtendU, _) => i64::from(a as u32),
                    (UnOp::ExtendS, _) => i64::from(a as i32),
                    other => panic!("unsupported {other:?}"),
                }
            }
            Expr::Load { ty, addr, offset } => {
                let at = (self.op(addr) + i64::from(*offset)) as usize;
                match ty {
                    MemTy::I64 => i64::from_le_bytes(self.mem[at..at + 8].try_into().unwrap()),
                    MemTy::I32 => {
                        i64::from(i32::from_le_bytes(self.mem[at..at + 4].try_into().unwrap()))
                    }
                    MemTy::U8 => i64::from(self.mem[at]),
                    MemTy::F64 => panic!("unsupported f64"),
                }
            }
            other => panic!("unsupported {other:?}"),
        })
    }

    fn run(&mut self, body: &[Inst]) -> Flow {
        for i in body {
            match i {
                Inst::Set(l, e) => match self.expr(e) {
                    Some(v) => self.locals[l.0 as usize] = v,
                    None => return Flow::Trap,
                },
                Inst::Store {
                    ty,
                    addr,
                    offset,
                    value,
                } => {
                    let at = (self.op(addr) + i64::from(*offset)) as usize;
                    let v = self.op(value);
                    match ty {
                        MemTy::I64 => self.mem[at..at + 8].copy_from_slice(&v.to_le_bytes()),
                        MemTy::I32 => {
                            self.mem[at..at + 4].copy_from_slice(&(v as i32).to_le_bytes())
                        }
                        MemTy::U8 => self.mem[at] = v as u8,
                        MemTy::F64 => panic!("unsupported f64"),
                    }
                }
                Inst::Block(b) => match self.run(b) {
                    Flow::Normal | Flow::Br(0) => {}
                    Flow::Br(n) => return Flow::Br(n - 1),
                    other => return other,
                },
                Inst::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    let b = if self.op(cond) as i32 != 0 {
                        then
                    } else {
                        otherwise
                    };
                    match self.run(b) {
                        Flow::Normal | Flow::Br(0) => {}
                        Flow::Br(n) => return Flow::Br(n - 1),
                        other => return other,
                    }
                }
                Inst::Loop(b) => loop {
                    match self.run(b) {
                        Flow::Br(0) => continue,
                        Flow::Normal => break,
                        Flow::Br(n) => return Flow::Br(n - 1),
                        other => return other,
                    }
                },
                Inst::Br(n) => return Flow::Br(*n),
                Inst::BrIf(c, n) => {
                    if self.op(c) as i32 != 0 {
                        return Flow::Br(*n);
                    }
                }
                Inst::Return(_) => return Flow::Return,
                Inst::Trap => return Flow::Trap,
                Inst::Pos(p) => self.line = p.line,
                Inst::Fault { reason, .. } => return Flow::Fault(reason.clone(), self.line),
                other => panic!("unsupported {other:?}"),
            }
        }
        Flow::Normal
    }
}

/// Run `r = <expr>` (or the statements `body`) over state `a` and `b`.
fn run(body: &str, a: i64, b: i64) -> End {
    let src = format!(
        "component C {{\n    var a = 0\n    var b = 0\n    var r = 0\n\n    on use(by: Player) {{\n        {body}\n    }}\n}}\n"
    );
    let parse = parse_file(&src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let prelude = prelude();
    let assets = Assets::default();
    let items = file_items(
        "t.pta",
        &parse.tree,
        &ItemCx {
            prelude: &prelude,
            assets: &assets,
            src: &src,
            amounts: &[],
            file: "",
            dialect: patina_sema::dialect::data_only(),
        },
    );
    assert!(items.diagnostics.is_empty(), "{:?}", items.diagnostics);
    let comp = &items.components[0];
    let sf = ast::SourceFile::cast(&parse.tree).unwrap();
    let syntax = prelude
        .words()
        .items(sf, patina_sema::surface::KindClass::Attached)
        .next()
        .unwrap();
    let members: Vec<_> = syntax.members().collect();
    let h = &comp.handlers[0];
    let ast::Member::Handler(hs) = members[h.member_index] else {
        panic!("a handler")
    };
    let checked = check_handler(comp, h, hs, &prelude);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let layout = frame::layout(comp);
    let lowered = lower_handler(&checked.body, &layout, &LineIndex::new(&src), 0);
    let f = &lowered.function;
    let mut m = Machine {
        f,
        locals: vec![0; f.locals.len()],
        mem: vec![0; 4096],
        line: 0,
    };
    // The frame table at 512 holds the one component's frame, at 1024.
    let frame = 1024i64;
    m.locals[0] = 512;
    m.mem[512..516].copy_from_slice(&(frame as i32).to_le_bytes());
    let slot = |i: usize| layout.slots[i].offset as usize + frame as usize;
    m.mem[slot(0)..slot(0) + 8].copy_from_slice(&a.to_le_bytes());
    m.mem[slot(1)..slot(1) + 8].copy_from_slice(&b.to_le_bytes());
    let _ = m.f;
    match m.run(&f.body) {
        Flow::Normal | Flow::Return => End::Value(i64::from_le_bytes(
            m.mem[slot(2)..slot(2) + 8].try_into().unwrap(),
        )),
        Flow::Fault(reason, line) => End::Fault(reason, line),
        Flow::Trap => End::Trap,
        Flow::Br(_) => panic!("a branch out of the body"),
    }
}

fn faults(body: &str, a: i64, b: i64, op: &str) {
    match run(body, a, b) {
        End::Fault(reason, line) => {
            assert!(
                reason.contains(&format!("`{op}` overflowed")),
                "{body} with {a}, {b}: {reason}"
            );
            assert_eq!(line, 7, "the fault names the statement's line");
        }
        other => panic!("{body} with {a}, {b}: wanted an overflow, got {other:?}"),
    }
}

const MAX: i64 = i64::MAX;
const MIN: i64 = i64::MIN;

#[test]
fn addition_faults_past_either_end() {
    assert_eq!(run("r = a + b", MAX - 1, 1), End::Value(MAX));
    assert_eq!(run("r = a + b", MIN, MAX), End::Value(-1));
    assert_eq!(run("r = a + b", -5, 3), End::Value(-2));
    faults("r = a + b", MAX, 1, "+");
    faults("r = a + b", MIN, -1, "+");
    faults("r = a + b", MAX, MAX, "+");
}

#[test]
fn subtraction_faults_past_either_end() {
    assert_eq!(run("r = a - b", MIN + 1, 1), End::Value(MIN));
    assert_eq!(run("r = a - b", -1, MAX), End::Value(MIN));
    faults("r = a - b", MIN, 1, "-");
    faults("r = a - b", MAX, -1, "-");
    faults("r = a - b", 0, MIN, "-");
}

#[test]
fn multiplication_faults_without_trapping_itself() {
    assert_eq!(
        run("r = a * b", 3_037_000_499, 3_037_000_499),
        End::Value(9_223_372_030_926_249_001)
    );
    assert_eq!(run("r = a * b", 0, MIN), End::Value(0));
    assert_eq!(run("r = a * b", MIN, 0), End::Value(0));
    assert_eq!(run("r = a * b", -1, MAX), End::Value(-MAX));
    assert_eq!(run("r = a * b", MAX, -1), End::Value(-MAX));
    assert_eq!(run("r = a * b", MIN, 1), End::Value(MIN));
    assert_eq!(run("r = a * b", -7, 6), End::Value(-42));
    faults("r = a * b", 3_037_000_500, 3_037_000_500, "*");
    // The one whose check would trap if it divided (`MIN div -1`), and its mirror.
    faults("r = a * b", -1, MIN, "*");
    faults("r = a * b", MIN, -1, "*");
    faults("r = a * b", MIN, 2, "*");
    faults("r = a * b", MAX, MAX, "*");
}

#[test]
fn compound_assignment_and_negation_fault_too() {
    assert_eq!(run("r = a\n        r += b", 1, 2), End::Value(3));
    match run("r = a\n        r += b", MAX, 1) {
        End::Fault(reason, line) => {
            assert!(reason.contains("`+` overflowed"), "{reason}");
            assert_eq!(line, 8);
        }
        other => panic!("{other:?}"),
    }
    faults("r = -a", MIN, 0, "-");
    assert_eq!(run("r = -a", MAX, 0), End::Value(-MAX));
    // `div` keeps its own fault for the one quotient past the end.
    match run("r = a div b", MIN, -1) {
        End::Fault(reason, _) => assert!(reason.contains("`div` overflowed"), "{reason}"),
        other => panic!("{other:?}"),
    }
}
