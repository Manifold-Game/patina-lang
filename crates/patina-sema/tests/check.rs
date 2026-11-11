//! The checker over small sources, against a test prelude shaped like a host's.

use patina_host::{BindingId, EventParam, EventSig, MethodSig, ParamSig, Prelude, SurfaceTy};
use patina_sema::{Diagnostic, Ty, check_handler, file_items};
use patina_syntax::{LineIndex, ast, parse_file};

fn prelude() -> Prelude {
    Prelude {
        events: vec![EventSig {
            name: "use".into(),
            params: vec![EventParam {
                name: "user".into(),
                ty: SurfaceTy::Entity,
                filters: vec![SurfaceTy::Player],
            }],
            id: BindingId(1),
            doc: String::new(),
        }],
        methods: vec![MethodSig {
            receiver: SurfaceTy::Player,
            name: "tell".into(),
            params: vec![ParamSig {
                name: "message".into(),
                ty: SurfaceTy::Text,
            }],
            result: SurfaceTy::Unit,
            id: BindingId(2),
            server_only: true,
            computes_only: false,
            doc: String::new(),
        }],
    }
}

/// Every diagnostic, items first, as `(line, code, message)`.
fn check(src: &str) -> (Vec<(u32, &'static str, String)>, Vec<Diagnostic>) {
    let parse = parse_file(src);
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let p = prelude();
    let items = file_items("scripts/t.pta", &parse.tree, &p);
    let mut all = items.diagnostics.clone();
    let sf = ast::SourceFile::cast(&parse.tree).unwrap();
    for (comp_sig, comp) in items.components.iter().zip(sf.components()) {
        let members: Vec<_> = comp.members().collect();
        for h in &comp_sig.handlers {
            let ast::Member::Handler(syntax) = members[h.member_index] else {
                panic!()
            };
            let checked = check_handler(comp_sig, h, syntax, &p);
            all.extend(checked.diagnostics);
        }
    }
    let ix = LineIndex::new(src);
    (
        all.iter()
            .map(|d| (ix.line_col(d.range.start).line, d.code, d.message.clone()))
            .collect(),
        all,
    )
}

const COUNTER: &str = "component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
        let lap = clicks % 10 == 0
        if lap {
            by.tell(\"Ten more!\")
        }
    }
}
";

#[test]
fn the_counter_checks() {
    let (d, _) = check(COUNTER);
    assert!(d.is_empty(), "{d:?}");
    let parse = parse_file(COUNTER);
    let items = file_items("scripts/t.pta", &parse.tree, &prelude());
    let c = &items.components[0];
    assert_eq!(c.vars[0].ty, Ty::Int);
    assert_eq!(c.handlers[0].params[0].ty, Ty::Player);
    assert_eq!(c.handlers[0].params[0].filter, Some(Ty::Player));
}

#[test]
fn adding_a_string_to_an_int_points_at_the_string() {
    let src = COUNTER.replace("clicks += 1", "clicks += \"a\"");
    let (d, all) = check(&src);
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].0, 5);
    assert_eq!(d[0].1, "P0306");
    let at = &src[all[0].range.start as usize..all[0].range.end as usize];
    assert_eq!(at, "\"a\"");
}

#[test]
fn a_misspelled_event_offers_the_right_one() {
    let (d, all) = check(&COUNTER.replace("on use(", "on uze("));
    assert_eq!(d[0].1, "P0501");
    assert_eq!(all[0].fixes[0].edits[0].insert, "use");
}

#[test]
fn self_dot_is_refused_and_members_are_bare() {
    let (d, _) = check(&COUNTER.replace("clicks += 1", "self.clicks += 1"));
    assert!(d.iter().any(|x| x.1 == "P0310" || x.1 == "P0204"), "{d:?}");
}

#[test]
fn a_local_may_not_reuse_a_member_name() {
    let (d, _) = check(&COUNTER.replace("let lap =", "let clicks ="));
    assert!(d.iter().any(|x| x.1 == "P0202"), "{d:?}");
}

#[test]
fn a_misspelled_function_offers_the_right_one() {
    let (d, all) = check(&COUNTER.replace("by.tell(", "by.tel("));
    assert_eq!(d[0].1, "P0206");
    assert_eq!(all[0].fixes[0].edits[0].insert, "tell");
}

#[test]
fn exact_division_is_not_whole_number_division() {
    let (d, all) = check(&COUNTER.replace("clicks % 10", "clicks / 10"));
    assert_eq!(d[0].1, "P0304");
    assert_eq!(all[0].fixes[0].edits[0].insert, "div");
}

#[test]
fn conditions_are_bools() {
    let (d, _) = check(&COUNTER.replace("if lap {", "if clicks {"));
    assert_eq!(d[0].1, "P0301");
    assert_eq!(d[0].0, 7);
}

#[test]
fn component_names_are_capitalized() {
    let (d, _) = check(&COUNTER.replace("component Counter", "component counter"));
    assert_eq!(d[0].1, "P0401");
}
