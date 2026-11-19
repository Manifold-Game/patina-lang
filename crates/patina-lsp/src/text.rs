//! Positions as the protocol counts them and as the compiler does.
//!
//! The compiler counts bytes from the start of the file (`TextRange`). LSP counts a
//! line and a character in that line, where a character is a UTF-16 code unit unless
//! the client and server agree on UTF-8 (`positionEncoding`, LSP 3.17). Lines end at
//! `\n`; a `\r` before it is part of the line, which is where every position LSP
//! clients send for a `\r\n` file lands anyway.

use patina_syntax::TextRange;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf16,
    Utf8,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf16 => "utf-16",
            Encoding::Utf8 => "utf-8",
        }
    }
}

/// Where each line of a text starts, for converting positions both ways.
pub struct Lines<'t> {
    text: &'t str,
    starts: Vec<u32>,
}

impl<'t> Lines<'t> {
    pub fn new(text: &'t str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i as u32 + 1))
            .collect();
        Lines { text, starts }
    }

    /// The line and character of byte `offset` (clamped to the text, and moved back
    /// to the start of the character it falls inside).
    pub fn position(&self, offset: u32, enc: Encoding) -> (u32, u32) {
        let mut offset = (offset as usize).min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.starts.partition_point(|s| *s as usize <= offset) - 1;
        let start = self.starts[line] as usize;
        let before = &self.text[start..offset];
        let character = match enc {
            Encoding::Utf8 => before.len(),
            Encoding::Utf16 => before.encode_utf16().count(),
        };
        (line as u32, character as u32)
    }

    /// The byte offset of `line` and `character`. A line past the end is the end of
    /// the text; a character past the end of its line is the line's end (LSP says
    /// it falls back so); one inside a character is that character's start.
    pub fn offset(&self, line: u32, character: u32, enc: Encoding) -> u32 {
        let Some(&start) = self.starts.get(line as usize) else {
            return self.text.len() as u32;
        };
        let end = self
            .starts
            .get(line as usize + 1)
            .map_or(self.text.len(), |n| *n as usize - 1);
        let row = &self.text[start as usize..end];
        let mut counted = 0u32;
        for (i, c) in row.char_indices() {
            let width = match enc {
                Encoding::Utf8 => c.len_utf8() as u32,
                Encoding::Utf16 => c.len_utf16() as u32,
            };
            if counted + width > character {
                return start + i as u32;
            }
            counted += width;
        }
        end as u32
    }

    pub fn range_json(&self, r: TextRange, enc: Encoding) -> Value {
        let (sl, sc) = self.position(r.start, enc);
        let (el, ec) = self.position(r.end, enc);
        json!({
            "start": { "line": sl, "character": sc },
            "end": { "line": el, "character": ec },
        })
    }

    /// The byte offset of an LSP `Position` object.
    pub fn offset_of(&self, pos: &Value, enc: Encoding) -> Option<u32> {
        let line = pos.get("line")?.as_u64()? as u32;
        let character = pos.get("character")?.as_u64()? as u32;
        Some(self.offset(line, character, enc))
    }

    /// The byte range of an LSP `Range` object.
    pub fn range_of(&self, range: &Value, enc: Encoding) -> Option<TextRange> {
        let start = self.offset_of(range.get("start")?, enc)?;
        let end = self.offset_of(range.get("end")?, enc)?;
        Some(TextRange::new(start.min(end), end.max(start)))
    }
}

/// Apply one `TextDocumentContentChangeEvent`: a range replaced, or the whole text
/// when it has no range.
pub fn apply_change(text: &mut String, change: &Value, enc: Encoding) -> Result<(), String> {
    let new = change
        .get("text")
        .and_then(Value::as_str)
        .ok_or("a change without text")?;
    match change.get("range") {
        None | Some(Value::Null) => {
            *text = new.to_string();
        }
        Some(range) => {
            let r = Lines::new(text)
                .range_of(range, enc)
                .ok_or("a change whose range is no range")?;
            text.replace_range(r.start as usize..r.end as usize, new);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
}
