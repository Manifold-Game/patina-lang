/// Whatever the tree parser cannot read yet, it must still finish and keep every
/// byte: every file of the corpus, scripts, mistakes and decision fragments.
#[test]
fn the_tree_parser_survives_every_example() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut stack = vec![root];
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
    assert!(n > 100, "found only {n} files");
}
