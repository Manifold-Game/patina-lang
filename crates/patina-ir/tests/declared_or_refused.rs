//! A declaration the compiler can't take is refused where it is written, never
//! dropped unsaid: a struct or an enum whose field or value it can't hold, and the
//! types a trait's signatures name.

mod support;

fn said(src: &str) -> String {
    patina_interp::front::render(src, &crate::support::diagnostics(src))
}

const P0933: &str =
    "P0933 a range is a setting's type: it bounds the values a host's editor offers";

/// A range is a setting's type only [E6]: as a struct's field or a case's value it is
/// refused at the range, and the struct or enum is declared all the same, so what
/// uses it says nothing more of it (it once vanished, and a use said P0208).
#[test]
fn a_range_as_a_fields_type_is_refused_at_the_field() {
    for (src, at) in [
        (
            "struct Band { level: 1..10 }
actor A {
    fn f() -> int {
        let b = Band(level: 3)
        return b.level
    }
}
",
            "1:22",
        ),
        (
            "struct Band { level: 0.0..1.0 }
actor A {
    fn f() -> float {
        let b = Band(level: 0.5)
        return b.level
    }
}
",
            "1:22",
        ),
        (
            "struct Band { levels: [1..10] }
actor A {
    fn f() -> int {
        let b = Band(levels: [3])
        return 0
    }
}
",
            "1:24",
        ),
        (
            "enum Hit {
    struck(power: 1..10)
    missed
}
actor A {
    fn f() {
        let h = Hit.missed
        let s = Hit.struck(power: 4)
    }
}
",
            "2:19",
        ),
    ] {
        assert_eq!(said(src), format!("{at} {P0933}\n"), "{src}");
    }
}

/// A struct or an enum the compiler can't hold for a reason no name gives (a list of
/// optionals, a list or a map as a case's value) is said at that field.
#[test]
fn a_field_this_compiler_cant_hold_is_said_at_the_field() {
    for (src, want) in [
        (
            "struct Odd { xs: [int?] }\n",
            "1:18 P0201 a struct's field can't be `[int?]` in this compiler\n",
        ),
        // A map beside it that the compiler holds is not what is said.
        (
            "struct Odd { m: [int: int], xs: [int?] }\n",
            "1:33 P0201 a struct's field can't be `[int?]` in this compiler\n",
        ),
        (
            "enum Many {\n    some(xs: [int])\n    none_\n}\n",
            "2:14 P0201 a case's value can't be `[int]` in this compiler\n",
        ),
        (
            "enum Many {\n    some(m: [int: int])\n}\n",
            "2:13 P0201 a case's value can't be `[int: int]` in this compiler\n",
        ),
    ] {
        assert_eq!(said(src), want, "{src}");
    }
    // What the compiler does hold is declared, and says nothing.
    for src in [
        "struct M { m: [int: [int: int]], o: int? }\n",
        "enum E {\n    a(x: int?)\n}\n",
    ] {
        assert_eq!(said(src), "", "{src}");
    }
}

/// The types a trait's signatures name are read where they are written: a name that
/// is no type, or a range, is said there, and an offer isn't blamed for it.
#[test]
fn a_traits_signatures_say_what_their_types_name() {
    let src = "trait T {
    event e(x: 1..10)
    fn f(l: Nope) -> Nope2
    fn g(l: 1..10) -> int => 1
    fn h() -> int fails Nope3
}
actor A: T {
    fn f(l: Nope) -> Nope2 {
        fail
    }
    fn h() -> int => 2
}
value trait V {
    fn v(l: 1..10) -> int
}
struct P: V {
    x: int
    fn v(l: int) -> int => x
}
";
    let got = said(src);
    for w in [
        format!("2:16 {P0933}"),
        "3:13 P0201 there is no type `Nope`".into(),
        "3:22 P0201 there is no type `Nope2`".into(),
        format!("4:13 {P0933}"),
        "5:25 P0201 there is no type `Nope3`".into(),
        format!("14:13 {P0933}"),
    ] {
        assert!(got.contains(&w), "{w}\n--\n{got}");
    }
    assert!(!got.contains("P0426"), "{got}");
}
