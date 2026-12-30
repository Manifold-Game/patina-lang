use super::*;
use patina_sema::HostPrelude;
use patina_sema::items::Const;

/// A list default reads as the list written out, so a hover shows that a call may
/// leave the parameter out.
#[test]
fn a_list_default_reads_as_the_list() {
    let p = HostPrelude::default();
    let ints = Ty::list(Ty::Int);
    assert_eq!(
        const_text(&p, &Const::List(vec![]), ints).as_deref(),
        Some("[]")
    );
    assert_eq!(
        const_text(&p, &Const::List(vec![Const::Int(3), Const::Int(4)]), ints).as_deref(),
        Some("[3, 4]")
    );
    assert_eq!(
        const_text(&p, &Const::List(vec![]), Ty::opt(ints)).as_deref(),
        Some("[]")
    );
}
