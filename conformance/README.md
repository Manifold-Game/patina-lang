# Conformance programs

Each folder is one decision of the design sketchbook, written out whole: the decided
sketch in `examples/decisions/<ID>/` (which only parses, and often has `…` standing for
code) as a complete mod that uses the decided construct as `docs/decisions.md` now
states it, with whatever definitions it needs. Each script's first comment names the
rule and the sketch it comes from, and says where it follows a later refinement of the
decision rather than the sketch.

The conformance ladder climbs these folders beside `examples/scripts/`
(`cargo run -p patina-corpus -- --ladder`, report in `docs/ladder.md`): each must parse,
check and compile, and a `mistakes/` folder's scripts must give the error the decision
designs. Every folder is built on the base library.

A program that fails is kept failing, as written: it is a decided construct the compiler
doesn't do yet (a gap), or a part the decision says is not built. Never change a program
to avoid its decided construct; fix the compiler, or record the decision's change.

Check one folder while writing it, without writing the ladder:

```
cargo run -p patina-corpus -- --ladder --only conformance/A1
```

Not written out (the sketch is studio output, a binding in a screen document, or server
output, with no code of its own): C5, E7, X7. C10's sketch is studio output too; its
folder writes the code the sketch implies.
