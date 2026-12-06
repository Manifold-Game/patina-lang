//! A handled failure undoes the failed call together with what its arguments did:
//! the arguments and the call are one nested run [A2, as amended by rung 12's open
//! question 2]. So `nest.put(beak.take()) ?? return` takes the stack inside the run
//! the failed put ends, and the take is undone with it: the stack stays in the
//! beak. Run in the interpreter's world, whose host writes down the run's marks.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

/// A magpie whose handler does `line`, beside `extra` members, with a nest that is
/// always full: what the handler asked of the host and the run's marks, and what
/// `seen` is after.
fn run(line: &str, extra: &str) -> (Vec<(String, Vec<Val>)>, i64) {
    let src = format!(
        "component Magpie {{
    needs beak: Carrier
    let nest: Container
    var seen = 0
{extra}
    on use(other) {{
        {line}
    }}
}}
"
    );
    let c = compile(&src);
    let name = c
        .bodies
        .iter()
        .map(|b| b.qualified.clone())
        .find(|q| q.starts_with("Magpie.") && q.contains("use"))
        .expect("the handler");
    let params: Vec<Val> = c.body(&name).lowered.function.params[3..]
        .iter()
        .map(|t| Val::zero(*t))
        .collect();
    let mut w = World::new(&c);
    // The nest is set (read unset, a placed thing's setting fails the run) and full:
    // `put` fails, its status first (anything but -1).
    w.set_var("Magpie", "nest", &[Val::I64(77)]);
    w.m.host.hook = Some(Box::new(|name, _, _| match name {
        "Container.put" => Some(vec![Val::I32(0)]),
        _ => None,
    }));
    w.call(&name, &params).unwrap();
    let log =
        w.m.host
            .log
            .iter()
            .filter(|e| e.name.starts_with("host:") || e.name.starts_with("run_"))
            .map(|e| (e.name.clone(), e.args.clone()))
            .collect();
    (log, w.int("Magpie", "seen"))
}

fn names(log: &[(String, Vec<Val>)]) -> Vec<&str> {
    log.iter().map(|(n, _)| n.as_str()).collect()
}

/// The marks of a put that fails with the take in its argument: the beak read and
/// the take inside the nested run the failed put ends.
const UNDONE: [&str; 5] = [
    "run_begin",
    "host:Entity.Carrier",
    "host:Carrier.take",
    "host:Container.put",
    "run_end",
];

#[test]
fn a_failed_put_undoes_the_take_in_its_argument() {
    let (log, _) = run("nest.put(beak.take()) ?? return", "");
    assert_eq!(names(&log), UNDONE);
    // The run ends failed: the host undoes the take with the put.
    assert_eq!(log[4].1, [Val::I32(0)]);
    // The same with `match`.
    let (log, _) = run(
        "match nest.put(beak.take()) {\n            .full => { return }\n            else => { }\n        }",
        "",
    );
    assert_eq!(names(&log), UNDONE);
    assert_eq!(log[4].1, [Val::I32(0)]);
    // And with `if let`, whose `else` is the failure.
    let (log, _) = run(
        "if let done = nest.put(beak.take()) { } else { return }",
        "",
    );
    assert_eq!(names(&log), UNDONE);
    assert_eq!(log[4].1, [Val::I32(0)]);
}

/// A function of the mod that fails, and one that changes `seen` and gives it.
const CHECKS: &str = "    fn check(n: int) fails PutError { fail .full }
    fn bump() -> int {
        seen += 1
        return seen
    }
";

#[test]
fn a_failed_call_undoes_what_its_arguments_changed() {
    // `bump` is the call's argument: the failed check undoes it, and `seen` is
    // as it was.
    let (log, seen) = run("check(bump()) ?? return", CHECKS);
    assert_eq!(seen, 0);
    assert_eq!(names(&log), ["run_begin", "run_end"]);
    assert_eq!(log[1].1, [Val::I32(0)]);
    // Worked out before the call, it is the run's own and stays.
    let (_, seen) = run("let n = bump()\n        check(n) ?? return", CHECKS);
    assert_eq!(seen, 1);
}
