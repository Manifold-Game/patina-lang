//! N08: a request's strings are the client's bytes, which the engine passes on
//! unread. Compiled against Manifold's real host bundle and run on the scripted
//! host, whose `diagnostics.log` refuses a message that isn't UTF-8 as the
//! canonical ABI does (a trap). A request carrying a string that isn't UTF-8 is
//! refused before its handler runs, with words in the mod's log at the handler; a
//! UTF-8 one runs. A mod whose requests carry no string carries no check. Fails
//! without an engine.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::scripted::Scripted;
use patina_interp::{Trap, Val};
use patina_manifold::requests::not_utf8_words;
use review_backend_support::*;

const NAMER: &str = "component Namer {
    var renames = 0
    var characters = 0

    on request rename(player: Player, to: string) {
        print(\"renamed to {to}\")
        renames += 1
        characters += to.length
    }
}
";

/// Where the test puts a request's value bytes for the guest.
const VALUES: u32 = 3 << 20;

/// `patina.request.Namer.rename` on entity 4, from the player with id (1, 2).
fn rename(run: &mut Run<'_>, bytes: &[u8], screen: bool) -> Result<(), Trap> {
    run.m.mem.ensure(VALUES + bytes.len() as u32 + 8);
    run.m.mem.write(VALUES, bytes).unwrap();
    run.call(
        "patina.request.Namer.rename",
        &[
            Val::I32(1),
            Val::I64(4),
            Val::I64(40),
            Val::I64(9),
            Val::I64(1),
            Val::I64(2),
            Val::I32(VALUES as i32),
            Val::I32(bytes.len() as i32),
            Val::I32(i32::from(screen)),
        ],
    )?;
    run.call("patina.rt.post", &[Val::I32(0)]).map(|_| ())
}

/// A client's string value: its length, then its bytes.
fn string(bytes: &[u8]) -> Vec<u8> {
    let mut b = vec![bytes.len() as u8];
    b.extend_from_slice(bytes);
    b
}

#[test]
fn a_request_with_a_string_that_is_not_utf8_is_refused_in_words() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("namer.pta", NAMER)]));
    wasmparser::Validator::new()
        .validate_all(&linked.core)
        .expect("the core module validates");
    assert!(
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name == patina_ir::strings::UTF8),
        "a mod whose request carries a string checks it"
    );
    let decls = declared(&backend, &linked);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("namer")), default_of(&decls, "namer"));
    players_mocks(&mut h, &backend, Vec::new);
    // The log's lines, and the canonical ABI's refusal of a string that isn't UTF-8.
    let lines: Rc<RefCell<Vec<(String, i32, i32)>>> = Rc::default();
    let seen = Rc::clone(&lines);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        let bytes = cx.bytes(args[1], args[2]);
        let Ok(text) = String::from_utf8(bytes) else {
            return Err(Trap::Host("the message is not UTF-8".into()));
        };
        seen.borrow_mut().push((text, args[0].i32(), args[4].i32()));
        Ok(vec![])
    });
    let mut run = Run::new(&linked, h);
    let state = |run: &mut Run<'_>| run.host().parts[&(4, part("namer"))].clone();
    // UTF-8, from client code and from a screen (a list of one `Str`, 4).
    rename(&mut run, &string("Zoë".as_bytes()), false).expect("runs");
    let mut screen = vec![1, 4];
    screen.extend(string("中".as_bytes()));
    rename(&mut run, &screen, true).expect("runs");
    assert_eq!(state(&mut run), Bytes::default().int(2).int(4).done());
    assert_eq!(
        lines
            .borrow()
            .iter()
            .map(|l| l.0.as_str())
            .collect::<Vec<_>>(),
        ["renamed to Zoë", "renamed to 中"]
    );
    // Not UTF-8, in either form: refused, nothing trapped, nothing changed, and
    // the words once each, a warning (level 3) at the handler.
    rename(&mut run, &string(b"Z\xffe"), false).expect("refused, not trapped");
    let mut screen = vec![1, 4];
    screen.extend(string(b"\xed\xa0\x80"));
    rename(&mut run, &screen, true).expect("refused, not trapped");
    assert_eq!(state(&mut run), Bytes::default().int(2).int(4).done());
    let words = not_utf8_words("Namer", "rename");
    let lines = lines.borrow();
    assert_eq!(lines.len(), 4, "{lines:#?}");
    for (text, level, site) in &lines[2..] {
        assert_eq!(text, &words);
        assert_eq!(*level, 3, "a warning");
        let pos = linked.pir.sites[*site as usize].pos;
        assert_eq!(pos.line, 5, "at the handler: {pos:?}");
    }
    assert!(words.contains("`rename`") && words.contains("`Namer`"));
}

/// A mod whose requests carry no string carries neither the check nor the words:
/// its requests decode as before N08, byte for byte.
#[test]
fn a_mod_without_a_string_request_has_no_check() {
    let Some(backend) = backend() else { return };
    let ints = NAMER
        .replace("to: string", "to: int")
        .replace("characters += to.length", "characters += to");
    let linked = linked(build(&backend, &[("namer.pta", &ints)]));
    assert!(
        !linked
            .pir
            .functions
            .iter()
            .any(|f| f.name == patina_ir::strings::UTF8)
    );
    let words = not_utf8_words("Namer", "rename");
    assert!(
        !linked.pir.data.iter().any(|d| d == words.as_bytes()),
        "no words"
    );
}
