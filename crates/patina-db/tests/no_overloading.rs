//! X6: there is no overloading by label (the owner's decision, 2026-12-04). A name is
//! one function; a new form of it is a parameter with a default.

mod review_sema_support;
use review_sema_support::alone;

#[test]
fn a_function_declared_twice_is_an_error() {
    let Some(o) = alone(
        "component Conveyor {
    var load = 0

    fn reset() {
        reset(hard: false)
    }

    fn reset(hard: bool) {
        load = 0
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let twice = e
        .iter()
        .find(|e| e.code == "P0402")
        .unwrap_or_else(|| panic!("the second `reset` is refused: {e:#?}"));
    assert_eq!((twice.line, twice.token.as_str()), (8, "reset"));
    assert_eq!(twice.message, "`reset` already belongs to `Conveyor`");
}

/// The new form is the one function with a default: the old call and the new both
/// fit it.
#[test]
fn a_new_form_is_a_parameter_with_a_default() {
    let Some(o) = alone(
        "component Conveyor {
    var load = 0
    var jams = 0

    fn reset(hard: bool = false) {
        load = 0
        if hard { jams += 1 }
    }

    on use(by: Player) {
        reset()
        reset(hard: true)
    }
}
",
    ) else {
        return;
    };
    o.clean();
}
