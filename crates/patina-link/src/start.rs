//! A member's starting value: one definition.
//!
//! A var or setting starts at the value its declaration gives. Three things need
//! that value: the frame a run works in (what code reads when the entity has no
//! bytes for the part yet), the default bytes the mod declares to the engine (what
//! a fresh entity is given), and the part codec that turns one into the other. They
//! once each had their own reading of it and disagreed (`none` of an optional enum
//! was -1 in code, case 0 in the declared default, and not stored in the frame at
//! all). Here the value is worked out once, as the flat cells code sees
//! ([`cells`]); the frame stores those cells and the declared bytes are those cells
//! encoded as the part encoder would encode them ([`encode`]), so they cannot
//! disagree. A type and constant with no rule is a build error, never a slot left
//! as it was.

use patina_host::value::{write_varint, zigzag};
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{Stored, stored};
use patina_ir::lower::{flat, none_of};
use patina_ir::{Local, MemTy, Module, Operand, ValTy};
use patina_sema::{Const, Repr, Ty};

/// One cell of a value in a frame: eight bytes.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    I32(i32),
    I64(i64),
    /// An `f64`, as its bits.
    F64(u64),
    /// Text (a string, an asset's key, a part's name, a text's message): its bytes,
    /// whose pointer and length share the cell.
    Text(Vec<u8>),
    /// A list written out (a `let` list setting): its items, each its own cells,
    /// `stride` bytes apart in memory the run builds; where they are and how many
    /// share the cell (rung 12, decided A, 2026-11-16).
    List {
        stride: u32,
        items: Vec<Vec<Cell>>,
    },
}

fn zero(t: ValTy) -> Cell {
    match t {
        ValTy::I32 => Cell::I32(0),
        ValTy::I64 => Cell::I64(0),
        _ => Cell::F64(0),
    }
}

/// The cells of a value of type `ty` nothing reads: as wide as [`cell_width`] says,
/// text empty and the rest zero.
fn zero_cells(ty: Ty) -> Vec<Cell> {
    match ty {
        t if patina_ir::frame::text_like(t) => vec![Cell::Text(Vec::new())],
        Ty::Struct(s) => s.fields.iter().flat_map(|(_, t)| zero_cells(*t)).collect(),
        Ty::Payload(p) => std::iter::once(Cell::I32(0))
            .chain(
                p.cases
                    .iter()
                    .flat_map(|(_, f)| f.iter().flat_map(|(_, t)| zero_cells(*t))),
            )
            .collect(),
        Ty::Opt(t) if t.has_niche() => zero_cells(*t),
        Ty::Opt(t) => std::iter::once(Cell::I32(0))
            .chain(zero_cells(*t))
            .collect(),
        t => flat(t).into_iter().map(zero).collect(),
    }
}

fn of_operand(o: &Operand) -> Cell {
    match o {
        Operand::I32(n) => Cell::I32(*n),
        Operand::I64(n) => Cell::I64(*n),
        Operand::F64(b) => Cell::F64(*b),
        _ => Cell::I32(0),
    }
}

/// The cells of a value of type `ty` that starts as `c`.
pub fn cells(
    ty: Ty,
    c: &Const,
    text: Option<&patina_ir::text::TextForm>,
) -> Result<Vec<Cell>, String> {
    Ok(match (ty, c) {
        // `none`: the value the type never takes, or a tag of 0 and zeros.
        (Ty::Opt(t), Const::None) if patina_ir::frame::text_like(*t) => {
            vec![Cell::I32(0), Cell::Text(Vec::new())]
        }
        (Ty::Opt(_), Const::None) => none_of(ty).iter().map(of_operand).collect(),
        (Ty::Opt(inner), c) if inner.has_niche() => cells(*inner, c, text)?,
        (Ty::Opt(inner), c) => {
            let mut v = vec![Cell::I32(1)];
            v.extend(cells(*inner, c, text)?);
            v
        }
        // A case of an enum whose cases carry values: its case, then every case's
        // values, its own as written and the others' at zero (no value is read from
        // a case the value isn't) [A3; Q45].
        (Ty::Payload(p), Const::Case(i, values)) => {
            let mut v = vec![Cell::I32(i32::from(*i))];
            for (ci, (_, fields)) in p.cases.iter().enumerate() {
                for (k, (_, t)) in fields.iter().enumerate() {
                    match values.get(k).filter(|_| ci == usize::from(*i)) {
                        Some(c) => v.extend(cells(*t, c, text)?),
                        None => v.extend(zero_cells(*t)),
                    }
                }
            }
            v
        }
        (Ty::Enum(_), Const::Enum(_, case)) => vec![Cell::I32(i32::from(*case))],
        (Ty::Bool, Const::Bool(x)) => vec![Cell::I32(i32::from(*x))],
        (t, Const::Float(bits)) if t.is_floating() => vec![Cell::F64(*bits)],
        (t, Const::Int(n)) if t.is_floating() => vec![Cell::F64((*n as f64).to_bits())],
        // An int, a conserved amount's mirror, a task's id, a placed thing's id.
        (t, Const::Int(n)) if stored(t) == Stored::I64 => vec![Cell::I64(*n)],
        (t, Const::Str(s) | Const::Asset(s) | Const::Part(s)) if stored(t) == Stored::Bytes => {
            vec![Cell::Text(text_bytes(t, s, text))]
        }
        // A struct setting: each field's cells in turn, in the struct's order [the
        // owner's decision, 2026-12-05].
        (Ty::Struct(st), Const::Struct(fields)) if fields.len() == st.fields.len() => {
            let mut v = Vec::new();
            for (c, (_, t)) in fields.iter().zip(&st.fields) {
                v.extend(cells(*t, c, text)?);
            }
            v
        }
        // A place setting, `Vec3(x:, y:, z:)`: its three axes in metres, in the
        // entity's frame [A2; the owner's decision, 2026-12-05].
        (Ty::Host(h), Const::Struct(axes)) if h.repr.is_layout("point") && axes.len() == 3 => {
            let mut v = Vec::new();
            for c in axes {
                v.extend(cells(Ty::Distance, c, text)?);
            }
            v
        }
        // A map starts empty: no rows, anywhere [A5].
        (Ty::Map(_), Const::Empty) => vec![Cell::I32(0), Cell::I32(0)],
        // A list setting: its items, each as its own value is.
        (Ty::List(item), Const::List(items)) => vec![Cell::List {
            stride: patina_ir::lower::list_stride(*item),
            items: items
                .iter()
                .map(|c| cells(*item, c, text))
                .collect::<Result<_, _>>()?,
        }],
        _ => {
            return Err(format!(
                "no starting value is defined for a {ty:?} written as {c:?} (a compiler bug)"
            ));
        }
    })
}

/// Store a member's starting value into its frame slot: the cells
/// [`cells`] gives, one every eight bytes. A value with no rule
/// is a build error. A backend fills a fresh frame with it.
pub fn store(
    b: &mut FnBuilder,
    m: &mut Module,
    frame: Local,
    offset: u32,
    ty: Ty,
    c: &Const,
    text: Option<&patina_ir::text::TextForm>,
) -> Result<(), String> {
    use patina_ir::frame::SLOT;
    // In the cell format (a struct, an optional) text takes two cells, where
    // its bytes are and how many, as the part's decoder leaves it; alone in its
    // slot, both share the one.
    let in_cells = matches!(patina_ir::frame::stored(ty), Stored::Cells(_));
    let mut k = 0u32;
    for cell in cells(ty, c, text)? {
        let at = offset + SLOT * k;
        k += 1;
        match cell {
            Cell::I32(n) => b.store(MemTy::I32, l(frame), at, i32c(n)),
            Cell::I64(n) => b.store(MemTy::I64, l(frame), at, i64c(n)),
            Cell::F64(bits) => b.store(MemTy::F64, l(frame), at, Operand::F64(bits)),
            Cell::Text(s) => {
                let n = s.len() as i32;
                let d = m.data(s);
                b.store(MemTy::I32, l(frame), at, Operand::Data(d));
                if in_cells {
                    b.store(MemTy::I32, l(frame), at + SLOT, i32c(n));
                    k += 1;
                } else {
                    b.store(MemTy::I32, l(frame), at + 4, i32c(n));
                }
            }
            // A list setting's declared items, built in this run's memory as a
            // list's rows are: each item's flat values eight bytes apart, a
            // text's pointer and length in two of them. The slot holds where
            // they are and how many [T3].
            Cell::List { stride, items } => {
                let size = (stride as usize * items.len()).max(8) as i32;
                let rows = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![i32c(size), i32c(8)],
                    &[ValTy::I32],
                )[0];
                for (j, item) in items.iter().enumerate() {
                    let mut row_at = j as u32 * stride;
                    for cell in item {
                        match cell {
                            Cell::I32(n) => b.store(MemTy::I32, l(rows), row_at, i32c(*n)),
                            Cell::I64(n) => b.store(MemTy::I64, l(rows), row_at, i64c(*n)),
                            Cell::F64(bits) => {
                                b.store(MemTy::F64, l(rows), row_at, Operand::F64(*bits))
                            }
                            Cell::Text(s) => {
                                let d = m.data(s.clone());
                                b.store(MemTy::I32, l(rows), row_at, Operand::Data(d));
                                row_at += patina_ir::frame::SLOT;
                                b.store(MemTy::I32, l(rows), row_at, i32c(s.len() as i32));
                            }
                            Cell::List { .. } => {
                                return Err("a list setting holds a list (a compiler bug)".into());
                            }
                        }
                        row_at += patina_ir::frame::SLOT;
                    }
                }
                b.store(MemTy::I32, l(frame), at, l(rows));
                b.store(MemTy::I32, l(frame), at + 4, i32c(items.len() as i32));
            }
        }
    }
    Ok(())
}

/// The bytes of a string's, a key's or a text's starting value: text for each reader
/// is its message, a key and no arguments [C11; screens-text-1].
fn text_bytes(ty: Ty, s: &str, text: Option<&patina_ir::text::TextForm>) -> Vec<u8> {
    match text {
        Some(form) if ty == Ty::Text => {
            patina_ir::text::literal(form, &patina_ir::text::Template::words(s))
        }
        _ => s.as_bytes().to_vec(),
    }
}

/// Whether a member of type `ty` travels in the cell format (`decode_cells` and
/// `encode_cells`): a place, a struct, an enum whose cases carry values, an
/// optional that says whether it is there, and an optional enum, which the engine
/// knows as an `Option` of the enum.
pub fn in_cells(ty: Ty) -> bool {
    matches!(stored(ty), Stored::Cells(_)) || matches!(ty, Ty::Opt(t) if matches!(*t, Ty::Enum(_)))
}

/// The postcard bytes of a member of type `ty` whose cells are `cells`: what the
/// part's encoder writes for a frame holding them.
pub fn encode(ty: Ty, cells: &[Cell], out: &mut Vec<u8>) -> Result<(), String> {
    encode_as(ty, cells, in_cells(ty), out)
}

/// [`encode`], in the cell format when `in_cell_format` says so: a part says which
/// of its members are (Manifold's `decls::Part::in_cells`: an optional of a niche a
/// screen reads [R9-4]).
pub fn encode_as(
    ty: Ty,
    cells: &[Cell],
    in_cell_format: bool,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let bad = || format!("the starting value of a {ty:?} has the wrong cells: {cells:?}");
    if let Ty::Conserved(_) = ty {
        // A mirror is a `U64`: a plain varint.
        let [Cell::I64(n)] = cells else {
            return Err(bad());
        };
        write_varint(*n as u64, out);
        return Ok(());
    }
    if let Ty::Map(_) = ty {
        // An empty list: its length.
        return match cells {
            [Cell::I32(0), Cell::I32(0)] => {
                write_varint(0, out);
                Ok(())
            }
            _ => Err(bad()),
        };
    }
    // A list setting: its length, then each item as its own value is encoded.
    if let Ty::List(item) = ty {
        let [Cell::List { items, .. }] = cells else {
            return Err(bad());
        };
        write_varint(items.len() as u64, out);
        for cells in items {
            encode(*item, cells, out)?;
        }
        return Ok(());
    }
    if in_cell_format {
        let mut k = 0;
        encode_cells(ty, cells, &mut k, out)?;
        return if k == cells.len() { Ok(()) } else { Err(bad()) };
    }
    match (stored(ty), cells) {
        (Stored::I64, [Cell::I64(n)]) => write_varint(zigzag(*n), out),
        (Stored::F64, [Cell::F64(bits)]) => {
            out.extend_from_slice(&f64::from_bits(*bits).to_le_bytes())
        }
        (Stored::I32, [Cell::I32(n)]) if ty == Ty::Bool => out.push(*n as u8),
        (Stored::I32, [Cell::I32(n)]) => write_varint(u64::from(*n as u32), out),
        (Stored::Bytes, [Cell::Text(s)]) => {
            write_varint(s.len() as u64, out);
            out.extend_from_slice(s);
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// How many cells a value of type `ty` takes in a starting value: its flat values,
/// but one for text or a key ([`Cell::Text`]).
fn cell_width(ty: Ty) -> usize {
    match ty {
        t if patina_ir::frame::text_like(t) => 1,
        Ty::Struct(s) => s.fields.iter().map(|(_, t)| cell_width(*t)).sum(),
        Ty::Payload(p) => {
            1 + p
                .cases
                .iter()
                .flat_map(|(_, f)| f.iter().map(|(_, t)| cell_width(*t)))
                .sum::<usize>()
        }
        Ty::Opt(t) if t.has_niche() => cell_width(*t),
        Ty::Opt(t) => 1 + cell_width(*t),
        t => flat(t).len(),
    }
}

/// `codec::encode_cells`, at compile time: the value of type `ty` in `cells` from
/// cell `*k`.
fn encode_cells(ty: Ty, cells: &[Cell], k: &mut usize, out: &mut Vec<u8>) -> Result<(), String> {
    let short = || format!("the starting value of a {ty:?} ends early: {cells:?}");
    let width = cell_width;
    match ty {
        // Text or a key: one cell, its length then its bytes [rung 13].
        t if patina_ir::frame::text_like(t) => {
            let Some(Cell::Text(s)) = cells.get(*k) else {
                return Err(short());
            };
            write_varint(s.len() as u64, out);
            out.extend_from_slice(s);
            *k += 1;
        }
        Ty::Struct(s) => {
            for (_, t) in &s.fields {
                encode_cells(*t, cells, k, out)?;
            }
        }
        Ty::Host(h) if h.repr.is_layout("point") => {
            for _ in 0..3 {
                let Some(Cell::F64(bits)) = cells.get(*k) else {
                    return Err(short());
                };
                out.extend_from_slice(&f64::from_bits(*bits).to_le_bytes());
                *k += 1;
            }
        }
        Ty::Opt(t) if t.has_niche() => {
            let none = none_of(ty).first().map(of_operand);
            let first = cells.get(*k).ok_or_else(short)?;
            let there = Some(first) != none.as_ref();
            out.push(u8::from(there));
            let start = *k;
            if there {
                let mut inner = start;
                encode_cells(*t, cells, &mut inner, out)?;
            }
            *k = start + width(*t);
        }
        Ty::Opt(t) => {
            let Some(Cell::I32(tag)) = cells.get(*k) else {
                return Err(short());
            };
            *k += 1;
            out.push(u8::from(*tag != 0));
            let start = *k;
            if *tag != 0 {
                let mut inner = start;
                encode_cells(*t, cells, &mut inner, out)?;
            }
            *k = start + width(*t);
        }
        Ty::Payload(p) => {
            let Some(Cell::I32(case)) = cells.get(*k) else {
                return Err(short());
            };
            *k += 1;
            write_varint(u64::from(*case as u32), out);
            for (ci, (_, fields)) in p.cases.iter().enumerate() {
                let start = *k;
                let w: usize = fields.iter().map(|(_, t)| width(*t)).sum();
                if ci as i32 == *case {
                    let mut inner = start;
                    for (_, t) in fields {
                        encode_cells(*t, cells, &mut inner, out)?;
                    }
                }
                *k = start + w;
            }
        }
        // A whole number: an int, a task, a moment, a time of day, a placed thing
        // or a handle, by its value [R9-4].
        t if (matches!(t, Ty::Int | Ty::Task | Ty::Moment) || t.is_clock())
            || matches!(t, Ty::Host(h) if matches!(h.repr, Repr::Placed | Repr::Handle)) =>
        {
            let Some(Cell::I64(n)) = cells.get(*k) else {
                return Err(short());
            };
            write_varint(zigzag(*n), out);
            *k += 1;
        }
        Ty::Bool => {
            let Some(Cell::I32(n)) = cells.get(*k) else {
                return Err(short());
            };
            out.push(*n as u8);
            *k += 1;
        }
        Ty::Enum(_) => {
            let Some(Cell::I32(n)) = cells.get(*k) else {
                return Err(short());
            };
            write_varint(u64::from(*n as u32), out);
            *k += 1;
        }
        // An `EntityRef`: its handle and its lasting id, plain varints.
        t if t.is_carrier() => {
            for _ in 0..2 {
                let Some(Cell::I64(n)) = cells.get(*k) else {
                    return Err(short());
                };
                write_varint(*n as u64, out);
                *k += 1;
            }
        }
        t if t.is_floating() => {
            let Some(Cell::F64(bits)) = cells.get(*k) else {
                return Err(short());
            };
            out.extend_from_slice(&f64::from_bits(*bits).to_le_bytes());
            *k += 1;
        }
        // Not kept in cells (the checker refuses such fields).
        other => *k += width(other),
    }
    Ok(())
}
