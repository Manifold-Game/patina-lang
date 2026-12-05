//! Text and screens (round 5, text-screens), built through every stage against
//! Manifold's real host bundle and run on a scripted host; without an engine it fails.
//!
//! - A text printed is the engine's `diagnostics.log-text` of its message: the log
//!   shows its key and arguments (E5).
//! - An enum case's name in text is its own message of the catalog, translated as
//!   any text the mod writes: a `Text` argument whose message's words are the case
//!   as players read it.

mod review_backend_support;

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use patina_manifold::Linked;
use review_backend_support::*;

/// An argument of the engine's message, as its wire form (postcard) holds it.
#[derive(Clone, Debug, PartialEq)]
enum Arg {
    Str(String),
    Int(i64),
    Float(f64),
    Text(Msg),
    Other(u64),
}

/// The engine's message: a key and named arguments.
#[derive(Clone, Debug, PartialEq)]
struct Msg {
    key: String,
    args: Vec<(String, Arg)>,
}

fn uvarint(b: &[u8], at: &mut usize) -> u64 {
    let mut n = 0u64;
    let mut shift = 0;
    loop {
        let byte = b[*at];
        *at += 1;
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return n;
        }
        shift += 7;
    }
}

fn string(b: &[u8], at: &mut usize) -> String {
    let n = uvarint(b, at) as usize;
    let s = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
    *at += n;
    s
}

/// The message at `at` in `b` (the engine's `LocalizedText`, its `LocArg` cases by
/// their postcard index).
fn msg(b: &[u8], at: &mut usize) -> Msg {
    let key = string(b, at);
    let n = uvarint(b, at);
    let mut args = Vec::new();
    for _ in 0..n {
        let name = string(b, at);
        let arg = match uvarint(b, at) {
            0 | 3 | 5 | 6 | 11 => Arg::Str(string(b, at)),
            1 => {
                let z = uvarint(b, at);
                Arg::Int(((z >> 1) as i64) ^ -((z & 1) as i64))
            }
            2 => {
                let x = f64::from_le_bytes(b[*at..*at + 8].try_into().unwrap());
                *at += 8;
                Arg::Float(x)
            }
            4 => Arg::Text(msg(b, at)),
            other => {
                uvarint(b, at);
                Arg::Other(other)
            }
        };
        args.push((name, arg));
    }
    Msg { key, args }
}

fn decode(bytes: &[u8]) -> Msg {
    let mut at = 0;
    let m = msg(bytes, &mut at);
    assert_eq!(at, bytes.len(), "the whole message: {m:?}");
    m
}

/// The catalog line of `key`, in the mod's catalog.
fn catalog_line(l: &Linked, key: &str) -> String {
    let id = key.rsplit('.').next().unwrap();
    l.data_files
        .iter()
        .filter(|(p, _)| p.ends_with("patina-text.ftl"))
        .flat_map(|(_, text)| text.lines())
        .find(|line| line.starts_with(&format!("text-{id} ")))
        .unwrap_or_else(|| panic!("no catalog line for `{key}`"))
        .to_string()
}

/// A line printed: its level and its message's bytes.
type Printed = (i32, Vec<u8>);

const SIGN: &str = "component Sign {
    sync var words: text = \"hello\"
    var said = 0

    on use(other) {
        let n = 3
        let counted: text = \"{n} words\"
        print(counted)
        print(words)
        print.warn(counted)
        said += 1
    }
}
";

/// A text printed goes to the engine's `log-text` as its message, the key and its
/// arguments, which the engine's log shows (`game.text.t… {n: 3}`); nothing goes to
/// the log of words, and the words stay the catalog's.
#[test]
fn a_printed_text_shows_its_key_and_arguments() {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("sign.pta", SIGN)]));
    let decls = declared(&backend, &l);
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("sign")), default_of(&decls, "sign"));
    h.parts.insert(
        (4, part("sign--public")),
        default_of(&decls, "sign--public"),
    );
    let printed: Rc<RefCell<Vec<Printed>>> = Rc::default();
    let seen = Rc::clone(&printed);
    h.on("manifold:core/diagnostics#log-text", move |cx, args| {
        seen.borrow_mut()
            .push((args[0].i32(), cx.bytes(args[1], args[2]).to_vec()));
        Ok(vec![])
    });
    let mut run = Run::new(&l, h);
    run.dispatch("Sign", "use", (4, 40), (5, 50)).unwrap();
    assert!(
        run.host().asked("manifold:core/diagnostics#log").is_empty(),
        "no text goes to the log of words"
    );
    let printed = printed.borrow();
    assert_eq!(printed.len(), 3, "{printed:?}");
    let counted = decode(&printed[0].1);
    assert!(counted.key.starts_with("game.text.t"), "{counted:?}");
    assert_eq!(counted.args, vec![("n".to_string(), Arg::Int(3))]);
    assert!(catalog_line(&l, &counted.key).ends_with("= { $n } words"));
    let words = decode(&printed[1].1);
    assert!(words.args.is_empty(), "{words:?}");
    assert!(catalog_line(&l, &words.key).ends_with("= hello"));
    // `print.warn` is the same message at its own level.
    assert_eq!(decode(&printed[2].1), counted);
    assert_ne!(printed[2].0, printed[0].0, "warn's level is not print's");
    // The words are the catalog's, not the module's.
    let data: Vec<u8> = l.pir.data.iter().flatten().copied().collect();
    assert!(!data.windows(6).any(|w| w == b" words"));
}

const PHASES: &str = "enum Phase { warm_up, red }

component Round {
    var phase = Phase.warm_up

    on use(player: Player) {
        player.tell(\"now {phase}\")
        phase = .red
        let shown: text = phase.name
        player.tell(shown)
        let as_words: string = \"{phase}\"
        print(as_words)
    }
}
";

/// A case's name in text is a message of the catalog: in `\"now {phase}\"` it is a
/// `Text` argument whose message's words are the case as players read it, and
/// `phase.name` as text is that message itself; in a `string` it stays words.
#[test]
fn an_enum_cases_name_in_text_is_a_message_of_the_catalog() {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("round.pta", PHASES)]));
    let mut h = Scripted::new();
    let decls = declared(&backend, &l);
    h.parts
        .insert((4, part("round")), default_of(&decls, "round"));
    players_mocks(&mut h, &backend, || {
        vec![Connected {
            peer: 9,
            high: 1,
            low: 2,
            body: Some((5, 50)),
        }]
    });
    // Each tell's message: the (pointer, length) pair of its arguments that holds
    // one of this mod's keys.
    let told: Rc<RefCell<Vec<Vec<u8>>>> = Rc::default();
    let keep = Rc::clone(&told);
    h.on("manifold:entity/messages#tell", move |cx, args| {
        let text = args
            .windows(2)
            .filter(|w| matches!((&w[0], &w[1]), (Val::I32(p), Val::I32(n)) if *p > 0 && *n > 6))
            .map(|w| cx.bytes(w[0], w[1]).to_vec())
            .find(|b| b.get(1..6) == Some(b"game.".as_slice()))
            .expect("a message");
        keep.borrow_mut().push(text);
        let rp = args.last().unwrap().i32() as u32;
        cx.u8(rp, 0);
        Ok(vec![])
    });
    let printed: Rc<RefCell<Vec<String>>> = Rc::default();
    let seen = Rc::clone(&printed);
    h.on("manifold:core/diagnostics#log", move |cx, args| {
        seen.borrow_mut()
            .push(String::from_utf8_lossy(&cx.bytes(args[1], args[2])).into_owned());
        Ok(vec![])
    });
    let mut run = Run::new(&l, h);
    run.dispatch("Round", "use", (4, 40), (5, 50)).unwrap();
    let told = told.borrow();
    assert_eq!(told.len(), 2);
    let now = decode(&told[0]);
    assert!(catalog_line(&l, &now.key).ends_with("= now { $phase_name }"));
    let [(name, Arg::Text(case))] = now.args.as_slice() else {
        panic!("the case is a message of its own: {now:?}")
    };
    assert_eq!(name, "phase_name");
    assert!(case.args.is_empty());
    assert!(catalog_line(&l, &case.key).ends_with("= Warm up"));
    let shown = decode(&told[1]);
    assert!(catalog_line(&l, &shown.key).ends_with("= Red"), "{shown:?}");
    // In a string, the case's name is words, the same for every reader.
    assert_eq!(printed.borrow().as_slice(), ["Red"]);
}
