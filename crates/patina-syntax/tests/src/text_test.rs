use super::*;

#[test]
fn lines_and_columns() {
    let ix = LineIndex::new("ab\ncd é\nx");
    assert_eq!(ix.line_col(0), LineCol { line: 1, col: 1 });
    assert_eq!(ix.line_col(4), LineCol { line: 2, col: 2 });
    assert_eq!(ix.line_col(8), LineCol { line: 2, col: 5 });
    assert_eq!(ix.line_col(9), LineCol { line: 3, col: 1 });
    assert_eq!(ix.line_text(2), "cd é");
}
