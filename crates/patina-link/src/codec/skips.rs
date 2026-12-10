//! Stepping past a value of any payload schema type ([`Skips`]).

use super::*;

/// Generates `skip` functions for schema types, each `(p) -> next`.
pub struct Skips<'s> {
    schemas: &'s Schemas,
    pub wanted: BTreeSet<String>,
    pub done: BTreeSet<String>,
    /// An enum walked only for some of its variants, by index: the ones the mod
    /// declares it hears (`HostEvent`). Any other is unknown, so the engine adding
    /// a variant moves no mod's bytes.
    pub only: BTreeMap<String, BTreeSet<u32>>,
}

pub fn skip_name(ty: &str) -> String {
    format!("patina.pc.skip.{ty}")
}

impl<'s> Skips<'s> {
    pub fn new(schemas: &'s Schemas) -> Self {
        Skips {
            schemas,
            wanted: BTreeSet::new(),
            done: BTreeSet::new(),
            only: BTreeMap::new(),
        }
    }

    /// Advance `p` past one value of `ty`.
    pub fn skip(&mut self, b: &mut FnBuilder, ty: &STy, p: Local) {
        match ty {
            STy::Prim(prim) => match prim {
                Prim::U8 | Prim::I8 | Prim::Bool => advance(b, p, i32c(1)),
                Prim::F32 => advance(b, p, i32c(4)),
                Prim::F64 => advance(b, p, i32c(8)),
                Prim::String | Prim::Bytes => {
                    let n = read_varint32(b, p);
                    advance(b, p, l(n));
                }
                _ => {
                    read_varint(b, p);
                }
            },
            STy::List(elem) => {
                let n = read_varint32(b, p);
                if **elem == STy::Prim(Prim::U8) {
                    advance(b, p, l(n));
                } else {
                    self.repeat(b, l(n), |s, b| s.skip(b, elem, p));
                }
            }
            STy::Map(k, v) => {
                let n = read_varint32(b, p);
                self.repeat(b, l(n), |s, b| {
                    s.skip(b, k, p);
                    s.skip(b, v, p);
                });
            }
            STy::Option(inner) => {
                let tag = b.load(MemTy::U8, l(p), 0);
                advance(b, p, i32c(1));
                b.if_(l(tag), |b| self.skip(b, inner, p));
            }
            STy::Tuple(items) => {
                for t in items {
                    self.skip(b, t, p);
                }
            }
            STy::Array(elem, len) => {
                if **elem == STy::Prim(Prim::U8) {
                    advance(b, p, i32c(*len as i32));
                } else {
                    for _ in 0..*len {
                        self.skip(b, elem, p);
                    }
                }
            }
            STy::Ref(name) => {
                self.wanted.insert(name.clone());
                let r = b.call_fn(&skip_name(name), vec![l(p)], &[ValTy::I32]);
                b.assign(p, patina_ir::Expr::Op(l(r[0])));
            }
        }
    }

    fn repeat(
        &mut self,
        b: &mut FnBuilder,
        n: Operand,
        body: impl FnOnce(&mut Self, &mut FnBuilder),
    ) {
        let i = b.set(ValTy::I32, patina_ir::Expr::Op(i32c(0)));
        let mut body = Some(body);
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), n.clone());
            b.emit(Inst::BrIf(l(done), 1));
            (body.take().expect("once"))(self, b);
            b.assign(
                i,
                patina_ir::Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)),
            );
            b.emit(Inst::Br(0));
        });
    }

    /// Skip a payload of an enum variant.
    pub fn skip_payload(&mut self, b: &mut FnBuilder, payload: &Payload, p: Local) {
        match payload {
            Payload::Unit => {}
            Payload::Tuple(items) => {
                for t in items {
                    self.skip(b, t, p);
                }
            }
            Payload::Struct(fields) => {
                for f in fields {
                    self.skip(b, &f.ty, p);
                }
            }
        }
    }

    /// The function for named type `name`.
    fn function(&mut self, name: &str) -> Result<Function, String> {
        let def = self.schemas.get(name)?.clone();
        let mut b = FnBuilder::new(skip_name(name), vec![ValTy::I32], vec![ValTy::I32]);
        let p = b.param(0);
        match def {
            TypeDef::Struct(fields) => {
                for f in &fields {
                    self.skip(&mut b, &f.ty, p);
                }
            }
            TypeDef::TupleStruct(items) => {
                for t in &items {
                    self.skip(&mut b, t, p);
                }
            }
            TypeDef::Enum(variants) => {
                let d = read_varint32(&mut b, p);
                let only = self.only.get(name).cloned();
                for v in variants
                    .iter()
                    .filter(|v| only.as_ref().is_none_or(|o| o.contains(&v.index)))
                {
                    let is = b.bin32(BinOp::Eq, l(d), i32c(v.index as i32));
                    b.if_(l(is), |b| {
                        self.skip_payload(b, &v.payload, p);
                        b.ret(vec![l(p)]);
                    });
                }
                // A variant the schema does not know: the payload cannot be walked.
                // The run fails, saying so.
                b.call_fn(UNKNOWN, vec![], &[]);
                b.emit(Inst::Trap);
            }
        }
        b.ret(vec![l(p)]);
        Ok(b.finish())
    }

    /// Every skip function asked for so far, and the ones they ask for.
    pub fn finish(mut self) -> Result<Vec<Function>, String> {
        let mut out = Vec::new();
        while let Some(name) = self
            .wanted
            .iter()
            .find(|n| !self.done.contains(*n))
            .cloned()
        {
            self.done.insert(name.clone());
            out.push(self.function(&name)?);
        }
        Ok(out)
    }
}
