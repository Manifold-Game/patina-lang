use super::*;
use wasmi::TrapCode;

#[test]
fn a_run_the_engine_stopped_says_why() {
    let why = |code: TrapCode, memory: usize| unsaid(&wasmi::Error::from(code), memory);
    assert_eq!(
        why(TrapCode::OutOfFuel, 0).as_deref(),
        Some(super::super::TOO_LONG)
    );
    assert_eq!(
        why(TrapCode::StackOverflow, 0).as_deref(),
        Some(super::super::TOO_DEEP)
    );
    assert_eq!(
        why(TrapCode::UnreachableCodeReached, 2 << 30).as_deref(),
        Some(super::super::TOO_BIG)
    );
    // A trap that says nothing of itself is left unsaid.
    assert_eq!(why(TrapCode::UnreachableCodeReached, 1 << 16), None);
    // What the host refused says so itself.
    let refused = unsaid(&refused("no such mod".into()), 0);
    assert_eq!(refused.as_deref(), Some("no such mod"));
}
