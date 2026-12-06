//! `ty::collect`: interned types freed in a long-running process (the language
//! server), and a handle kept past it refused when followed. A test binary of its
//! own: a collection frees every type of the process.

use patina_sema::Ty;
use patina_sema::ty::{StructTy, collect, interned};

fn point() -> Ty {
    Ty::strukt(StructTy {
        name: "Point".into(),
        fields: vec![("x".into(), Ty::Int), ("y".into(), Ty::Int)],
        unique: false,
        host: false,
    })
}

#[test]
fn collected_types_are_freed_and_a_kept_handle_is_refused() {
    let p = point();
    let list = Ty::list(p);
    // Interning makes equal values one: the same handle, compared by identity.
    assert_eq!(point(), p);
    assert_eq!(Ty::list(point()), list);
    assert_eq!(Ty::opt(Ty::list(p)), Ty::opt(list));
    assert_eq!(format!("{p:?}"), format!("{:?}", point()));
    assert!(interned() >= 3);

    // SAFETY: this test binary's one test; no reference into a type is alive.
    unsafe { collect() };
    assert_eq!(interned(), 0);

    // An old handle still copies and compares, and refuses to be followed.
    let kept = p;
    assert_eq!(kept, p);
    let followed = std::panic::catch_unwind(|| match kept {
        Ty::Struct(s) => s.name.clone(),
        _ => unreachable!(),
    });
    assert!(followed.is_err());

    // The same shape interned again is a new type, and a working one.
    let again = point();
    assert_ne!(again, p);
    let Ty::Struct(s) = again else { unreachable!() };
    assert_eq!(s.field("y"), Some((1, Ty::Int)));
    assert_eq!(interned(), 1);
}
