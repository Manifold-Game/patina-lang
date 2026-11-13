//! Byte ranges in a file, and turning them into lines and columns.

use std::fmt;

/// A half-open byte range `start..end` in one file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
}

impl TextRange {
    pub fn new(start: u32, end: u32) -> Self {
        debug_assert!(start <= end);
        TextRange { start, end }
    }

    /// An empty range at `offset`.
    pub fn empty(offset: u32) -> Self {
        TextRange::new(offset, offset)
    }

    pub fn len(self) -> u32 {
        self.end - self.start
    }

    pub fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// The smallest range covering both.
    pub fn cover(self, other: TextRange) -> TextRange {
        TextRange::new(self.start.min(other.start), self.end.max(other.end))
    }

    pub fn contains(self, offset: u32) -> bool {
        self.start <= offset && offset < self.end
    }
}

impl fmt::Display for TextRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}..{}", self.start, self.end)
    }
}

/// A position for people: 1-based line and column (columns count characters).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LineCol {
    pub line: u32,
    pub col: u32,
}

/// Where each line starts, for turning byte offsets into lines and columns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineIndex {
    starts: Vec<u32>,
    text: String,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i as u32 + 1);
            }
        }
        LineIndex {
            starts,
            text: text.to_string(),
        }
    }

    /// The 1-based line and column of byte `offset`.
    pub fn line_col(&self, offset: u32) -> LineCol {
        let line = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.starts[line] as usize + self.mark(line);
        let end = (offset as usize).min(self.text.len());
        let col = self.text.get(start..end).map_or(0, |s| s.chars().count()) as u32;
        LineCol {
            line: line as u32 + 1,
            col: col + 1,
        }
    }

    /// The text of 1-based `line`, without its line break.
    pub fn line_text(&self, line: u32) -> &str {
        let i = (line as usize).saturating_sub(1);
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self
            .starts
            .get(i + 1)
            .map_or(self.text.len(), |&e| e as usize);
        self.text[start as usize + self.mark(i)..end].trim_end_matches(['\n', '\r'])
    }

    /// The bytes of a byte-order mark opening 0-based `line`: only the first line can
    /// have one. An editor shows the mark as nothing, so it is no column and no part
    /// of the line's text.
    fn mark(&self, line: usize) -> usize {
        if line == 0 && self.text.starts_with(crate::lex::BOM) {
            crate::lex::BOM.len_utf8()
        } else {
            0
        }
    }

    pub fn line_count(&self) -> u32 {
        self.starts.len() as u32
    }
}

#[cfg(test)]
mod tests {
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
}
