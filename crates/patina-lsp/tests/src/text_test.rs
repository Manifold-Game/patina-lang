use super::*;

const TEXT: &str = "a\n// é𝄞x\r\nlast";

#[test]
fn positions_count_utf16_units_or_bytes() {
    let l = Lines::new(TEXT);
    let x = TEXT.find('x').unwrap() as u32;
    // `// é𝄞` is 3 + 1 + 2 UTF-16 units and 3 + 2 + 4 bytes.
    assert_eq!(l.position(x, Encoding::Utf16), (1, 6));
    assert_eq!(l.position(x, Encoding::Utf8), (1, 9));
    assert_eq!(l.offset(1, 6, Encoding::Utf16), x);
    assert_eq!(l.offset(1, 9, Encoding::Utf8), x);
    for at in 0..=TEXT.len() as u32 {
        if TEXT.is_char_boundary(at as usize) {
            for enc in [Encoding::Utf16, Encoding::Utf8] {
                let (line, ch) = l.position(at, enc);
                assert_eq!(l.offset(line, ch, enc), at, "{at} {enc:?}");
            }
        }
    }
}

#[test]
fn positions_past_the_end_fall_back() {
    let l = Lines::new(TEXT);
    assert_eq!(l.offset(0, 99, Encoding::Utf16), 1, "the end of line 0");
    assert_eq!(l.offset(9, 0, Encoding::Utf16), TEXT.len() as u32);
    // Inside the surrogate pair: the start of the character.
    let clef = TEXT.find('𝄞').unwrap() as u32;
    assert_eq!(l.offset(1, 5, Encoding::Utf16), clef);
    assert_eq!(l.position(clef + 1, Encoding::Utf8), (1, 5));
}

#[test]
fn changes_apply_by_range_or_whole() {
    let mut t = TEXT.to_string();
    let change = json!({
        "range": { "start": { "line": 1, "character": 6 }, "end": { "line": 1, "character": 7 } },
        "text": "yz",
    });
    apply_change(&mut t, &change, Encoding::Utf16).unwrap();
    assert_eq!(t, "a\n// é𝄞yz\r\nlast");
    apply_change(&mut t, &json!({ "text": "new" }), Encoding::Utf16).unwrap();
    assert_eq!(t, "new");
}
