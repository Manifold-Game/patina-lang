/// Whatever the tree parser cannot read yet, it must still finish and keep every
/// byte: every file of the core's corpus (the toy host's conformance cases, their
/// mistakes, its prelude and example). A host holds its own corpus to the same.
#[test]
fn the_tree_parser_survives_every_example() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut stack = vec![
        here.join("../../conformance/core"),
        here.join("../../hosts/toy"),
    ];
    let mut n = 0;
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "pta") {
                let src = std::fs::read_to_string(&p).unwrap();
                let parse = super::parse_file(&src);
                assert_eq!(parse.tree.text(), src, "{}", p.display());
                n += 1;
            }
        }
    }
    assert!(n >= 30, "found only {n} files");
}
