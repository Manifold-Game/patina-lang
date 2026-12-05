//! Debugging and speed decisions (proofs-d): what a `print` hands the engine's script
//! log (its level, its words and its site, which the module's site table maps to its
//! file and line), a `print` in predicted code run on the presser's machine, and a
//! negative literal in a loop's list compiled as a literal. Fails without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

const LOG: &str = "manifold:core/diagnostics#log";

type Said = Rc<RefCell<Vec<(i32, String, i32)>>>;

/// Keep each log line: its level's case, its words and its site.
fn listen(h: &mut Scripted) -> Said {
    let said: Said = Default::default();
    let into = Rc::clone(&said);
    h.on(LOG, move |cx, args| {
        into.borrow_mut()
            .push((args[0].i32(), cx.text(args[1], args[2]), args[4].i32()));
        Ok(vec![])
    });
    said
}

const PRINTER: &str = "component Printer {
    var n = 0

    on use(other) {
        n += 1
        print(\"use {n}\")
        print.warn(\"warned\")
    }
}
";

/// `print(…)` writes a line to the script log with its file and line: the call names
/// its site, which the module's site table maps to `scripts/printer.pta` and the
/// print's line [debugging decisions, 2026-11-09].
#[test]
fn a_printed_line_names_its_file_and_line() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("printer.pta", PRINTER)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("printer")), Bytes::default().int(0).done());
    let said = listen(&mut h);
    let mut run = Run::new(&linked, h);
    run.dispatch("Printer", "use", (4, 40), (5, 50)).unwrap();
    let said = said.borrow().clone();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[0].1, "use 1");
    assert_eq!(said[1].1, "warned");
    assert_ne!(said[0].0, said[1].0, "each at its level");
    let line_of = |needle: &str| {
        PRINTER
            .lines()
            .position(|l| l.contains(needle))
            .map(|i| i as u32 + 1)
            .unwrap()
    };
    for ((_, _, site), needle) in said.iter().zip(["print(", "print.warn("]) {
        let pos = &linked.pir.sites[*site as usize].pos;
        assert_eq!(
            linked.pir.files[pos.file as usize].path,
            "scripts/printer.pta"
        );
        assert_eq!(pos.line, line_of(needle), "{needle}");
    }
}

const TALKER: &str = "component Talker {
    sync var n = 0

    predicted on press(@game:cast) {
        n += 1
        print(\"pressed {n}\")
    }
}
";

/// In predicted code `print` runs on both machines: the presser's machine writes its
/// own line, outside `server { }`.
#[test]
fn a_print_in_predicted_code_runs_on_the_pressers_machine() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("talker.pta", TALKER)]));
    for server in [false, true] {
        let mut h = Scripted::new();
        h.server = server;
        h.parts
            .insert((7, part("talker--public")), Bytes::default().int(0).done());
        h.on("manifold:entity/entity#ref-of", |cx, args| {
            let rp = args[1].i32() as u32;
            cx.u8(rp, 0);
            cx.u8(rp + 8, 1);
            cx.u64(rp + 16, args[0].i64() as u64);
            cx.u64(rp + 24, 70);
            Ok(vec![])
        });
        let said = listen(&mut h);
        let mut run = Run::new(&linked, h);
        run.predicted("Talker.press@game:cast", 7, Trigger::Press)
            .unwrap_or_else(|e| panic!("server {server}: {e:?}"));
        let said = said.borrow().clone();
        assert_eq!(
            said.iter().map(|s| s.1.as_str()).collect::<Vec<_>>(),
            ["pressed 1"],
            "server {server}"
        );
    }
}

/// The polish list (C08): a negative number in a `for` loop's list is a literal, not
/// a value worked out at run time.
#[test]
fn a_negative_literal_in_a_loops_list_is_a_literal() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "l.pta",
            "component L {\n    var t = 0\n    on use(by: Player) {\n        for n in [-1, 2, -3] {\n            t += n\n        }\n    }\n}\n",
        )],
    ));
    let f = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name == "L.use")
        .expect("the handler");
    let pir = patina_ir::print::function(f);
    for literal in ["= -1i64", "= 2i64", "= -3i64"] {
        assert!(pir.contains(literal), "{literal}:\n{pir}");
    }
    assert!(
        !pir.contains("Sub.I64 0i64"),
        "no negation at run time:\n{pir}"
    );
}
