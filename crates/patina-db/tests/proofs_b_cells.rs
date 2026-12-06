//! Proofs of decided rules of unique values in maps (decision-proofs, unit
//! r4/proofs-b): an entry's row shows coins as 0, the 257th cell's put fails in
//! words naming map entries, and an entry whose cell holds less than its row fails
//! the run that takes it out, in its own words. Each mod is built from a string
//! against Manifold's real host bundle and run on a scripted host; fails without an
//! engine.

mod review_backend_support;

use patina_interp::Trap;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const TILL: &str = "pub amount Coins

component Till {
    var m: [int: Coins] = [:]

    on use(other) {
        m[7] = Coins.mint(3, reason: \"fee\")
    }
}
";

/// A scripted host whose `mint` gives held value 7 and whose `put` answers `put`.
fn till(put_fails_with: Option<u8>) -> Scripted {
    let mut h = Scripted::new();
    h.server = true;
    h.on("manifold:item/amounts#mint", |cx, args| {
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        cx.u32(rp + 4, 7);
        cx.u32(rp + 8, 7);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#put", move |cx, args| {
        let rp = args.last().unwrap().i32() as u32;
        match put_fails_with {
            None => cx.u8(rp, 0),
            Some(case) => {
                cx.u8(rp, 1);
                cx.u8(rp + 8, case);
                cx.u64(rp + 16, 0);
            }
        }
        Ok(vec![])
    });
    h
}

/// Coins put in a map's entry are kept in its cell; the entry's row shows them as 0.
#[test]
fn a_map_entrys_row_shows_coins_as_0() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("till.pta", TILL)]));
    let mut h = till(None);
    h.parts
        .insert((4, part("till")), Bytes::default().uint(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Till", "use", (4, 40), (5, 50)).unwrap();
    assert_eq!(run.host().asked("manifold:item/amounts#put").len(), 1);
    assert_eq!(
        run.host().parts[&(4, part("till"))],
        Bytes::default().uint(1).int(7).int(0).done(),
        "one entry, key 7, its coins a 0 in the row"
    );
}

/// The engine's `too-many-cells` (case 4) on a map entry's put: the 257th cell. The
/// run fails at the line, in words that name map entries, and keeps nothing.
#[test]
fn the_257th_puts_words_name_map_entries() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("till.pta", TILL)]));
    let mut h = till(Some(4));
    let start = Bytes::default().uint(0).done();
    h.parts.insert((4, part("till")), start.clone());
    let mut run = Run::new(&linked, h);
    let got = run.dispatch("Till", "use", (4, 40), (5, 50));
    assert!(matches!(got, Err(Trap::Unreachable { line: 7 })), "{got:?}");
    let why = run.host().failing.last().expect("a reason is given");
    assert!(
        why.contains("the entity holds as many cells as it may")
            && why.contains("each map entry's item or coins"),
        "{why}"
    );
    assert_eq!(run.host().parts[&(4, part("till"))], start);
}

const OUT: &str = "pub amount Coins

component Till {
    var m: [int: Coins] = [:]

    on use(other) {
        let c = m.remove(7) ?? return
        c.burn(reason: \"spent\")
    }
}
";

/// An entry whose cell holds less than its row shows: the take out of the cell is
/// refused (`not-enough`), and the run that takes it out fails at the line in its
/// own words.
#[test]
fn an_entry_whose_cell_holds_less_fails_the_run_that_takes_it_out() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("till.pta", OUT)]));
    let mut h = Scripted::new();
    h.server = true;
    h.on("manifold:item/amounts#value-of", |cx, args| {
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        cx.u64(rp + 8, 5);
        Ok(vec![])
    });
    h.on("manifold:item/amounts#take", |cx, args| {
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 1);
        cx.u8(rp + 8, 0);
        cx.u64(rp + 16, 2);
        Ok(vec![])
    });
    let start = Bytes::default().uint(1).int(7).int(0).done();
    h.parts.insert((4, part("till")), start.clone());
    let mut run = Run::new(&linked, h);
    let got = run.dispatch("Till", "use", (4, 40), (5, 50));
    assert!(matches!(got, Err(Trap::Unreachable { line: 7 })), "{got:?}");
    let why = run.host().failing.last().expect("a reason is given");
    assert!(
        why.contains("`m[7]` shows coins its cell doesn't hold"),
        "{why}"
    );
    assert_eq!(run.host().parts[&(4, part("till"))], start);
}
