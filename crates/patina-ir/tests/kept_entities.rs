//! An entity a paused call keeps (rung 9, T6). Its frame holds the entity's lasting
//! id alone: a handle is only good inside one run, and after a save, a restart and
//! a load the same entity has another. So each time the call goes on, the handle is
//! asked for again by the id. Run by the PIR interpreter, whose host says what
//! handle an id has now.

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Val;
use patina_interp::front::compile;
use patina_interp::world::World;
use patina_ir::lower::task_rt;

const DRILL: &str = "component Drill {
    var running: Task? = none

    fn later(who: Entity, maybe: Entity?) {
        wait 1s
        who.despawn()
        if let m = maybe { m.despawn() }
        let same = who
        wait 1s
        same.despawn()
        if let m = maybe { m.despawn() }
    }

    on use(by: Entity) {
        running = start later(by, maybe: none)
    }
}
";

/// The handle changes under a paused call, and the call uses the one of the run it
/// is in; an entity that is gone has the handle no entity has; `none` stays `none`
/// and nothing is asked for it.
#[test]
fn a_kept_entity_is_found_again_each_time_the_call_goes_on() {
    let c = compile(DRILL);
    let mut w = World::new(&c);
    // What the host is asked (`again`, by lasting id) and what it answers: 56 as
    // the task starts, 57 after its first wait, and nothing after its second.
    let asked: Rc<RefCell<Vec<i64>>> = Rc::default();
    let answers = RefCell::new(vec![None, Some(57), Some(56)]);
    let seen = Rc::clone(&asked);
    w.m.host.again = Some(Box::new(move |id| {
        seen.borrow_mut().push(id);
        answers.borrow_mut().pop().flatten()
    }));
    let despawned: Rc<RefCell<Vec<(i64, i64)>>> = Rc::default();
    let log = Rc::clone(&despawned);
    w.m.host.hook = Some(Box::new(move |name, args, _| {
        if name == "Entity.despawn" {
            log.borrow_mut().push((args[0].i64(), args[1].i64()));
        }
        None
    }));

    // Handle 55 as the handler hears of it; its lasting id is 9000.
    w.call("Drill.use", &[Val::I64(55), Val::I64(9000)])
        .unwrap();
    w.run(100).unwrap();
    assert_eq!(
        *asked.borrow(),
        [9000, 9000, 9000],
        "once as the task starts, once after each wait; never for `none`"
    );
    assert_eq!(
        *despawned.borrow(),
        [(57, 9000), (task_rt::GONE, 9000)],
        "the handle of the run it is in; then the handle of nothing"
    );
}

/// The frame holds no handle: what a paused call keeps of an entity is its lasting
/// id (a varint), so the bytes do not change when the handle does.
#[test]
fn a_frame_keeps_the_lasting_id_alone() {
    let c = compile(DRILL);
    let frame = |handle: i64| {
        let mut w = World::new(&c);
        w.m.host.again = Some(Box::new(|_| Some(1)));
        w.call("Drill.use", &[Val::I64(handle), Val::I64(9000)])
            .unwrap();
        w.advance(5).unwrap();
        let task = w.tasks.first().expect("the call is paused");
        task.stack
            .iter()
            .map(|f| f.bytes.clone())
            .collect::<Vec<_>>()
    };
    let (a, b) = (frame(55), frame(0x7fff_ffff_ffff));
    assert_eq!(a, b);
    // One frame: the id (9000 as a zigzag varint is three bytes), `maybe`'s "not
    // there" and its id of nothing.
    assert_eq!(a.len(), 1, "{a:?}");
    assert!(a[0].len() <= 6, "{a:?}");
}
