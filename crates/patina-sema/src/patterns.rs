//! Which values a `match`'s arms take between them, when their patterns look inside a
//! case's values (`.b(.x)`, `.pair(true, _)`): whether the arms of one case cover all
//! of it [C18].

use patina_syntax::ast;

use crate::prelude::HostPrelude;
use crate::ty::Ty;

/// What a pattern inside a case's value takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Any value: a name, `_`.
    Any,
    /// Case `.0` of its enum (a bool's are `false` and `true`), its values these.
    Case(usize, Vec<Shape>),
    /// One value of too many to list: a number, a text. Or a pattern refused already.
    One,
}

/// The steps a check may take: patterns that need more are taken to leave some out,
/// which `else` settles.
const MOST_STEPS: usize = 20_000;

/// What `p` takes of a value of type `ty`.
pub(crate) fn shape(prelude: &HostPrelude, p: ast::Pattern<'_>, ty: Ty) -> Shape {
    match (p.kind(), ty) {
        (ast::PatternKind::Name(_), _) => Shape::Any,
        (ast::PatternKind::Word(w), Ty::Bool) if w.text == "false" => Shape::Case(0, Vec::new()),
        (ast::PatternKind::Word(w), Ty::Bool) if w.text == "true" => Shape::Case(1, Vec::new()),
        (ast::PatternKind::Case(n), Ty::Enum(e)) => prelude
            .enums
            .get(usize::from(e))
            .and_then(|e| e.cases.iter().position(|c| *c == n.text))
            .map_or(Shape::One, |i| Shape::Case(i, Vec::new())),
        (ast::PatternKind::Case(n), Ty::Payload(pl)) => {
            let Some(i) = pl.cases.iter().position(|(c, _)| *c == n.text) else {
                return Shape::One;
            };
            match values(prelude, p, &pl.cases[i].1) {
                Some(values) => Shape::Case(i, values),
                None => Shape::One,
            }
        }
        _ => Shape::One,
    }
}

/// What the values of case pattern `p` take, for a case that carries `fields`: any,
/// when it names none (`.b`). `None` when it names another number of them.
pub(crate) fn values(
    prelude: &HostPrelude,
    p: ast::Pattern<'_>,
    fields: &[(String, Ty)],
) -> Option<Vec<Shape>> {
    let Some(vs) = p.case_values() else {
        return Some(vec![Shape::Any; fields.len()]);
    };
    (vs.len() == fields.len()).then(|| {
        (vs.iter().zip(fields))
            .map(|(v, (_, t))| shape(prelude, v.pattern, *t))
            .collect()
    })
}

/// Whether `rows`, each the patterns of one arm for a case's values of types `tys`,
/// take every value between them.
pub(crate) fn covers(prelude: &HostPrelude, rows: &[Vec<Shape>], tys: &[Ty]) -> bool {
    covers_in(prelude, rows, tys, &mut 0)
}

fn covers_in(prelude: &HostPrelude, rows: &[Vec<Shape>], tys: &[Ty], steps: &mut usize) -> bool {
    *steps += 1;
    if rows.is_empty() || *steps > MOST_STEPS {
        return false;
    }
    let Some((ty, rest)) = tys.split_first() else {
        return true;
    };
    // The rows for one case of the first value: it and what it carries in its place.
    let of = |case: usize, carries: usize| -> Vec<Vec<Shape>> {
        rows.iter()
            .filter_map(|r| {
                let mut row = match &r[0] {
                    Shape::Any => vec![Shape::Any; carries],
                    Shape::Case(c, vs) if *c == case => vs.clone(),
                    _ => return None,
                };
                row.extend_from_slice(&r[1..]);
                Some(row)
            })
            .collect()
    };
    let looked_at = rows.iter().any(|r| matches!(r[0], Shape::Case(..)));
    match cases(prelude, *ty).filter(|_| looked_at) {
        Some(cases) => cases.iter().enumerate().all(|(c, carried)| {
            let mut tys = carried.clone();
            tys.extend_from_slice(rest);
            covers_in(prelude, &of(c, carried.len()), &tys, steps)
        }),
        // Only the arms that take any value here.
        None => {
            let rows: Vec<Vec<Shape>> = (rows.iter())
                .filter(|r| r[0] == Shape::Any)
                .map(|r| r[1..].to_vec())
                .collect();
            covers_in(prelude, &rows, rest, steps)
        }
    }
}

/// The cases of a type that has a fixed set of them, each with the types it carries.
/// Another mod's enum may gain one later [O1].
fn cases(prelude: &HostPrelude, ty: Ty) -> Option<Vec<Vec<Ty>>> {
    match ty {
        Ty::Bool => Some(vec![Vec::new(), Vec::new()]),
        Ty::Enum(e) => {
            let e = prelude.enums.get(usize::from(e))?;
            (!prelude.is_foreign(&e.name)).then(|| vec![Vec::new(); e.cases.len()])
        }
        Ty::Payload(p) => (!prelude.is_foreign(&p.name)
            && prelude.role_ty(patina_host::roles::TypeRole::Area) != Some(ty))
        .then(|| {
            (p.cases.iter())
                .map(|(_, fields)| fields.iter().map(|(_, t)| *t).collect())
                .collect()
        }),
        _ => None,
    }
}
