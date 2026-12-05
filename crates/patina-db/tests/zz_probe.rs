mod review_backend_support;
use review_backend_support::*;

fn kind(v: &patina_host::Value) -> String { format!("{v:?}") }

#[test]
fn zz_probe() {
    let backend = backend().expect("an engine");
    for src in [
        "enum Why { ok, too_poor(need: int) }\ncomponent Till {\n    sync var why: Why = .ok\n    on use(other) { why = .too_poor(need: 3) }\n}\n",
        "pub amount Coins\ncomponent Till {\n    sync var gold: Coins = Coins.zero\n}\n",
        "component Till {\n    var a: Area? = none\n    on use(other) { a = Area.column(BlockPos(x: 1, y: 2, z: 3), radius: 2, height: 4) }\n}\n",
        "component Shop {\n    var n = 0\n    on request buy(player: Player, k: int) { n += k }\n}\nclient component Hud {\n    on frame { requests.send(Shop.buy, k: 1, on: me) }\n}\n",
        "component Door {\n    var n = 0\n}\ncomponent Shop {\n    var n = 0\n    on request pick(player: Player, thing: Entity with Door) { n += 1 }\n}\n",
    ] {
        let b = build(&backend, &[("m.pta", src)]);
        let errs: Vec<String> = b.diagnostics.iter().filter(|d| d.is_error()).map(|d| format!("{} {}", d.code, d.message)).collect();
        eprintln!("PROBE {src}\n  errs {errs:?}");
        if let Some(l) = b.linked {
            let decls = declared(&backend, &l);
            for local in ["till", "till--public"] {
                for manifest in items(at(&decls, "server")) {
                    for c in items(at(manifest, "components")) {
                        if text(at(c, "local_id")) == local {
                            eprintln!("  PART {local}: {}", kind(at(c, "schema")));
                        }
                    }
                }
            }
        }
    }
}
