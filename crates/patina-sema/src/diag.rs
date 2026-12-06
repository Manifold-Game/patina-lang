//! One diagnostic type for every stage (docs/compiler-architecture.md, "Error
//! reporting"): a stable code, a primary span on the token the mistake is about, a
//! message in the creator's terms, help, labelled secondary spans and quick fixes.

use std::fmt::Write as _;

use patina_syntax::{LineIndex, TextRange};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
}

/// A text edit a quick fix makes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Edit {
    pub range: TextRange,
    pub insert: String,
    /// The file it edits, as the mod names it, when that is not the diagnostic's
    /// own: a block's definition, which `b2`'s fix adds a property to [B2].
    pub file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Fix {
    pub title: String,
    pub edits: Vec<Edit>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    pub severity: Severity,
    /// `P0301`: stable across releases, so the studio and tests can name it.
    pub code: &'static str,
    /// The file, as the mod names it (`scripts/counter.pta`).
    pub file: String,
    /// The token the mistake is about.
    pub range: TextRange,
    pub message: String,
    pub help: Option<String>,
    /// Notes at places in the diagnostic's own file.
    pub labels: Vec<(TextRange, String)>,
    /// Notes at places in a file named (`scripts/a.pta`), which may be another's:
    /// the file, the place, and what is there.
    pub elsewhere: Vec<(String, TextRange, String)>,
    pub fixes: Vec<Fix>,
}

/// How a type of the host's is named when the mod has a type of the same name
/// ([`crate::prelude::HostPrelude::shadowed`]): a marked name, which a message's
/// words turn into "the engine's `Aim`" ([`said`]).
pub fn engines(name: &str) -> String {
    format!("{ENGINES}{name}")
}

const ENGINES: &str = "engine's ";

/// Code naming a type [`engines`] marked, as it is written: `engine.Body` for
/// "engine's Body" [the owner's decision, 2026-12-04].
pub fn as_code(text: &str) -> String {
    text.replace(ENGINES, "engine.")
}

/// A message as it is shown: `` `engine's Aim` `` reads "the engine's `Aim`".
fn said(text: String) -> String {
    if !text.contains(ENGINES) {
        return text;
    }
    // "a `engine's Motion`" reads "the engine's `Motion`": the article goes.
    let text = text
        .replace(&format!("an `{ENGINES}"), &format!("`{ENGINES}"))
        .replace(&format!("a `{ENGINES}"), &format!("`{ENGINES}"));
    let mut out = String::with_capacity(text.len() + 8);
    let mut rest = text.as_str();
    let marked = format!("`{ENGINES}");
    while let Some(at) = rest.find(&marked) {
        out.push_str(&rest[..at]);
        out.push_str("the engine's `");
        rest = &rest[at + marked.len()..];
    }
    out.push_str(rest);
    // Not in backticks (inside a list's or an optional's name): as it is.
    out
}

impl Diagnostic {
    pub fn error(code: &'static str, range: TextRange, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Error,
            code,
            file: String::new(),
            range,
            message: said(message.into()),
            help: None,
            labels: Vec::new(),
            elsewhere: Vec::new(),
            fixes: Vec::new(),
        }
    }

    pub fn warning(code: &'static str, range: TextRange, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(code, range, message)
        }
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(said(help.into()));
        self
    }

    pub fn label(mut self, range: TextRange, text: impl Into<String>) -> Self {
        self.labels.push((range, said(text.into())));
        self
    }

    /// A note at a place in file `file`, which may be another than the
    /// diagnostic's (a function declared in another script).
    pub fn label_in(mut self, file: &str, range: TextRange, text: impl Into<String>) -> Self {
        self.elsewhere
            .push((file.to_string(), range, said(text.into())));
        self
    }

    pub fn fix(
        mut self,
        title: impl Into<String>,
        range: TextRange,
        insert: impl Into<String>,
    ) -> Self {
        self.fixes.push(Fix {
            title: title.into(),
            edits: vec![Edit {
                range,
                insert: insert.into(),
                file: None,
            }],
        });
        self
    }

    /// A fix of several edits, each in its own file when it names one.
    pub fn fix_edits(mut self, title: impl Into<String>, edits: Vec<Edit>) -> Self {
        self.fixes.push(Fix {
            title: title.into(),
            edits,
        });
        self
    }

    pub fn in_file(mut self, file: &str) -> Self {
        self.file = file.to_string();
        self
    }

    /// [`Self::in_file`], unless it already names one: what a script's items say of
    /// another file (a block's definition) stays that file's.
    pub fn or_file(self, file: &str) -> Self {
        if self.file.is_empty() {
            self.in_file(file)
        } else {
            self
        }
    }

    /// Move every range by `delta` bytes (a cached body's diagnostics, reused after
    /// the text above it changed length). `None` when a range would start before
    /// the file or past what a range can say: a compiler bug its caller reports.
    pub fn shifted(mut self, delta: i64) -> Option<Self> {
        let shift = |r: TextRange| -> Option<TextRange> {
            let start = u32::try_from(i64::from(r.start) + delta).ok()?;
            let end = u32::try_from(i64::from(r.end) + delta).ok()?;
            Some(TextRange::new(start, end))
        };
        self.range = shift(self.range)?;
        for (r, _) in &mut self.labels {
            *r = shift(*r)?;
        }
        // An edit in another file (a block's definition) stays where it is.
        for f in &mut self.fixes {
            for e in f.edits.iter_mut().filter(|e| e.file.is_none()) {
                e.range = shift(e.range)?;
            }
        }
        Some(self)
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// The diagnostic as the CLI prints it: `file:line:col`, the message, the source
    /// line with a caret under the token, then labels and help. A note in another
    /// file names the file alone: [`Self::render_with`] gives its line too.
    pub fn render(&self, index: &LineIndex) -> String {
        self.render_with(index, &|_| None)
    }

    /// [`Self::render`], with `text_of` giving another file's text, for the lines
    /// of the notes in it: `declared here (scripts/a.pta:3)`.
    pub fn render_with(
        &self,
        index: &LineIndex,
        text_of: &dyn Fn(&str) -> Option<String>,
    ) -> String {
        let at = index.line_col(self.range.start);
        let mut out = String::new();
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let _ = writeln!(out, "{sev}[{}]: {}", self.code, self.message);
        let _ = writeln!(out, "  --> {}:{}:{}", self.file, at.line, at.col);
        let text = index.line_text(at.line);
        let width = index
            .line_col(self.range.end.max(self.range.start + 1))
            .col
            .saturating_sub(at.col)
            .max(1) as usize;
        let gutter = at.line.to_string().len();
        let _ = writeln!(out, "{:gutter$} |", "");
        let _ = writeln!(out, "{} | {}", at.line, text);
        let _ = writeln!(
            out,
            "{:gutter$} | {}{}",
            "",
            " ".repeat(at.col as usize - 1),
            "^".repeat(width)
        );
        for (range, label) in &self.labels {
            let l = index.line_col(range.start);
            let _ = writeln!(out, "{:gutter$} = note: {label} (line {})", "", l.line);
        }
        for (file, range, label) in &self.elsewhere {
            let line = if *file == self.file {
                Some(index.line_col(range.start).line)
            } else {
                text_of(file).map(|t| LineIndex::new(&t).line_col(range.start).line)
            };
            let _ = match line {
                Some(line) => writeln!(out, "{:gutter$} = note: {label} ({file}:{line})", ""),
                None => writeln!(out, "{:gutter$} = note: {label} ({file})", ""),
            };
        }
        if let Some(help) = &self.help {
            let _ = writeln!(out, "{:gutter$} = help: {help}", "");
        }
        for fix in &self.fixes {
            let _ = writeln!(out, "{:gutter$} = fix: {}", "", fix.title);
        }
        out
    }
}

/// A file's name without its folders, as a message names it: `magpie.ron` for
/// `data/brains/magpie.ron`.
pub fn file_name(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

/// Diagnostics both the core's rules and a host's ([`crate::dialect::Dialect`])
/// raise, under one code: the text is made here, once, and each side calls these.
/// Their codes are the core's; a host never declares them.
pub mod common {
    use patina_syntax::TextRange;

    use super::Diagnostic;

    /// P0201: a type is written that nothing declares.
    pub fn no_type(at: TextRange, name: &str) -> Diagnostic {
        Diagnostic::error("P0201", at, format!("there is no type `{name}`"))
    }

    /// P0501: a handler hears an event nothing declares.
    pub fn no_event(at: TextRange, event: &str) -> Diagnostic {
        Diagnostic::error("P0501", at, format!("there is no event `{event}`"))
    }

    /// P0502: a handler takes more values than its event gives. `gives` is how
    /// many the event gives; `extra` is the first parameter with no value.
    pub fn nothing_for(at: TextRange, event: &str, gives: usize, extra: &str) -> Diagnostic {
        Diagnostic::error(
            "P0502",
            at,
            format!("`{event}` gives {gives} value(s); there is nothing for `{extra}`"),
        )
    }

    /// P0503: a handler's parameter is written with another type than the value
    /// its event gives there. `value` says which value (`value`, `second value`),
    /// `given` and `written` are the two types as messages name them.
    pub fn value_is_not(
        at: TextRange,
        event: &str,
        value: &str,
        given: &str,
        written: &str,
    ) -> Diagnostic {
        Diagnostic::error(
            "P0503",
            at,
            format!("`{event}`'s {value} is {given}, so it can't be {written}"),
        )
    }

    /// P0506: a handler of an event that gives nothing is written with parameters.
    pub fn given_nothing(at: TextRange, handler: &str) -> Diagnostic {
        Diagnostic::error("P0506", at, format!("`{handler}` is given nothing"))
    }
}
