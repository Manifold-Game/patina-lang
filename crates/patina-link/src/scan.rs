//! Reading a module's code: every instruction of a body at any depth, and what a
//! body or a module calls. A backend asks these to decide which of its glue a mod
//! needs: only what the code calls is made.

use patina_ir::{Callee, Inst, Module};

/// Every instruction of a body, the nested ones too, without recursion: generated
/// code nests about 770 deep at the parser's limit, and a walk should not cost
/// stack by how deep code nests.
pub fn each_inst<'a>(body: &'a [Inst], visit: &mut dyn FnMut(&'a Inst)) {
    let mut stack = vec![body.iter()];
    while let Some(top) = stack.last_mut() {
        let Some(i) = top.next() else {
            stack.pop();
            continue;
        };
        visit(i);
        match i {
            Inst::Block(b) | Inst::Loop(b) => stack.push(b.iter()),
            Inst::If {
                then, otherwise, ..
            } => {
                stack.push(otherwise.iter());
                stack.push(then.iter());
            }
            _ => {}
        }
    }
}

/// Where a body's first statement is.
pub fn first_pos(body: &[Inst]) -> Option<patina_ir::SrcPos> {
    let mut at = None;
    each_inst(body, &mut |i| {
        if let (Inst::Pos(p), None) = (i, at) {
            at = Some(*p);
        }
    });
    at
}

/// Whether a body calls function `name`.
pub fn calls(body: &[Inst], name: &str) -> bool {
    let mut found = false;
    each_inst(body, &mut |i| {
        if let Inst::Call {
            callee: Callee::Func(n),
            ..
        } = i
        {
            found |= n == name;
        }
    });
    found
}

/// How many values the module's code gives function `name` where it calls it: none
/// when nothing calls it.
pub fn call_arity(m: &Module, name: &str) -> Option<usize> {
    let mut arity = None;
    for f in &m.functions {
        each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(n),
                args,
                ..
            } = i
                && n == name
            {
                arity = Some(args.len());
            }
        });
    }
    arity
}

/// Every function whose name starts with `prefix` that a body calls.
pub fn calls_with_prefix(
    body: &[Inst],
    prefix: &str,
    found: &mut std::collections::BTreeSet<String>,
) {
    each_inst(body, &mut |i| {
        if let Inst::Call {
            callee: Callee::Func(name),
            ..
        } = i
            && name.starts_with(prefix)
        {
            found.insert(name.clone());
        }
    });
}

/// Every `patina.remote.` function a body calls.
pub fn remote_calls(body: &[Inst], found: &mut dyn FnMut(&str)) {
    each_inst(body, &mut |i| {
        if let Inst::Call {
            callee: Callee::Func(name),
            ..
        } = i
            && name.starts_with("patina.remote.")
        {
            found(name)
        }
    });
}

/// Whether any function of the module calls `name`.
pub fn module_calls(m: &Module, name: &str) -> bool {
    let mut found = false;
    for f in &m.functions {
        each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(n),
                ..
            } = i
                && n == name
            {
                found = true;
            }
        });
    }
    found
}

/// Every function of the module's bodies named `<prefix><rest>`: each `rest`, once.
pub fn called_with_prefix(m: &Module, prefix: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for f in &m.functions {
        each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Func(name),
                ..
            } = i
                && let Some(rest) = name.strip_prefix(prefix)
                && !found.iter().any(|x| x == rest)
            {
                found.push(rest.to_string());
            }
        });
    }
    found
}
