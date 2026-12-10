use super::*;

#[test]
fn changes_name_the_lines() {
    let text = changes("a.pta", "x\ny\nz\n", "x\ny1\ny2\nz\n");
    assert_eq!(text, "a.pta:2: not formatted\n  -y\n  +y1\n  +y2\n");
}

#[test]
fn only_line_ends() {
    assert_eq!(
        changes("a.pta", "x\r\n", "x\n"),
        "a.pta: not formatted (line ends)\n"
    );
}
