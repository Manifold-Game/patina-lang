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

/// The code `code` as a diagnostic holds one: a host's own code from its profile
/// (a side's refusal, [`patina_host::surface::Refusal`]), kept once for the run, so
/// each distinct code costs its text once.
pub fn code_of(code: &str) -> &'static str {
    use std::collections::BTreeSet;
    use std::sync::{Mutex, OnceLock};
    static CODES: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let mut codes = CODES
        .get_or_init(|| Mutex::new(BTreeSet::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(c) = codes.get(code) {
        return c;
    }
    let c: &'static str = Box::leak(code.to_string().into_boxed_str());
    codes.insert(c);
    c
}

/// How a host's type is named when the mod has a type of the same name
/// ([`crate::prelude::HostPrelude::shadowed`]): marked with the host's words, which
/// a message turns into "the engine's `Aim`" ([`said`]), code into `engine.Aim`
/// ([`as_code`]) and anything else shown into "engine's Aim" ([`plain`]).
///
/// The host's phrases for itself (Manifold's `engine's` and `engine`: its profile's
/// `host's` and `host` words, [`crate::surface::Words::host`]) travel in the mark, so
/// a message names the host without the profile in reach.
pub fn host_named(words: HostWords<'_>, name: &str) -> String {
    format!(
        "{MARK}{}{SEP}{}{END}{name}",
        words.possessive, words.qualifier
    )
}

/// Whether `name` is a host's type [`host_named`] marked.
pub fn is_host_named(name: &str) -> bool {
    name.starts_with(MARK)
}

/// The host's phrases for itself, which [`host_named`] marks a name with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostWords<'a> {
    /// The host as an owner: `engine's`.
    pub possessive: &'a str,
    /// The host as code names it before its own type: `engine`.
    pub qualifier: &'a str,
}

impl HostWords<'static> {
    /// The core's neutral words, for a host that gives none.
    pub const NEUTRAL: HostWords<'static> = HostWords {
        possessive: "host's",
        qualifier: "host",
    };
}

/// The mark's delimiters: private-use characters, which no source or message holds.
const MARK: char = '\u{E000}';
const SEP: char = '\u{E001}';
const END: char = '\u{E002}';

/// `text` with each [`host_named`] mark rewritten by `each(possessive, qualifier,
/// out)`, which writes what stands for the mark up to the name onto `out`, the
/// rewritten text so far.
fn marks(text: &str, mut each: impl FnMut(&str, &str, &mut String)) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        out.push_str(&rest[..at]);
        let after = &rest[at + MARK.len_utf8()..];
        let (Some(sep), Some(end)) = (after.find(SEP), after.find(END)) else {
            out.push_str(&rest[at..]);
            return out;
        };
        each(&after[..sep], &after[sep + SEP.len_utf8()..end], &mut out);
        rest = &after[end + END.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// Code naming a type [`host_named`] marked, as it is written: `engine.Body` for
/// "engine's Body" [the owner's decision, 2026-12-04].
pub fn as_code(text: &str) -> String {
    if !text.contains(MARK) {
        return text.to_string();
    }
    marks(text, |_, qualifier, out| {
        out.push_str(qualifier);
        out.push('.');
    })
}

/// Text holding a [`host_named`] mark as it is shown outside a message (an editor's
/// hover): "engine's Body".
pub fn plain(text: &str) -> String {
    if !text.contains(MARK) {
        return text.to_string();
    }
    marks(text, |possessive, _, out| {
        out.push_str(possessive);
        out.push(' ');
    })
}

/// A message as it is shown: `` `engine's Aim` `` reads "the engine's `Aim`".
fn said(text: String) -> String {
    if !text.contains(MARK) {
        return text;
    }
    // "a `engine's Motion`" reads "the engine's `Motion`": the article goes.
    let text = text
        .replace(&format!("an `{MARK}"), &format!("`{MARK}"))
        .replace(&format!("a `{MARK}"), &format!("`{MARK}"));
    // In backticks, the host's words go before them; not in backticks (inside a
    // list's or an optional's name), the name reads as it is.
    marks(&text, |possessive, _, out| {
        if out.ends_with('`') {
            out.pop();
            out.push_str("the ");
            out.push_str(possessive);
            out.push_str(" `");
        } else {
            out.push_str(possessive);
            out.push(' ');
        }
    })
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

    /// A syntax error as a diagnostic: its help and its quick fix with it.
    pub fn syntax(e: &patina_syntax::TreeSyntaxError) -> Self {
        let mut d = Diagnostic::error(e.code, e.range, e.message.clone());
        if let Some(h) = &e.help {
            d = d.help(h.clone());
        }
        if let Some(f) = &e.fix {
            d = d.fix(f.title.clone(), f.range, f.insert.clone());
        }
        d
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

    /// P0301: a timer's interval, `written` at `at`, that the core can't work out for
    /// a host that has no code of its own to ask it with [T5].
    pub fn no_interval(at: TextRange, written: &str) -> Diagnostic {
        Diagnostic::error(
            "P0301",
            at,
            format!(
                "`on every` takes a time worked out before the mod runs, and `{written}` isn't one"
            ),
        )
        .help("write it from times (`2s`), the settings, `*` and `/`: `on every 1 / rate`")
    }

    /// P0830: a rollback modifier (Manifold's `predicted`, written at `at`) on a
    /// handler of `event`, which isn't one of the events the profile lets it stand
    /// on [P2]. The modifier, its events and the sides are the profile's words.
    pub fn rollback_on_wrong_event(words: Words<'_>, at: TextRange, event: &str) -> Diagnostic {
        let (word, events) = words
            .0
            .modifiers
            .iter()
            .find(|(_, m)| m.class == ModifierClass::Rollback)
            .map_or(("rollback", &[][..]), |(w, m)| (w.as_str(), &m.events[..]));
        let events: Vec<String> = events.iter().map(|e| format!("`on {e}`")).collect();
        Diagnostic::error(
            "P0830",
            at,
            format!(
                "`{event}` can't be {word}: only {} run on {}",
                and_list(&events),
                words.noun("local machine")
            ),
        )
        .help(format!(
            "{} run on {}; remove `{word}`",
            words.noun("rollback others"),
            words.noun("authority")
        ))
        .fix(
            format!("Remove {word}"),
            TextRange::new(at.start, at.end + 1),
            String::new(),
        )
    }

    /// P0853: a handler of `event` in code on the local side, which hears only what
    /// the host sends there [P6; rung 14; dec: `sync` events]. The profile's phrases
    /// say what it hears.
    pub fn local_hears(words: Words<'_>, range: TextRange, event: &str) -> Diagnostic {
        Diagnostic::error(
            "P0853",
            range,
            format!("{}, not `on {event}`", words.noun("local hears")),
        )
        .help(words.noun("local hears help").to_string())
    }

    /// P0514: a local-only action (`@{action}`) named outside local code, by `what`
    /// (`on press`, `input.held`): the authority never hears it [P1, D5;
    /// client-team]. The profile's phrases say what such an action is.
    pub fn local_action(
        words: Words<'_>,
        range: TextRange,
        action: &str,
        what: &str,
    ) -> Diagnostic {
        Diagnostic::error(
            "P0514",
            range,
            format!(
                "`@{action}` is {}: only {} hears it, so `{what}` can't",
                words.noun("local action"),
                words.noun("local code")
            ),
        )
        .help(words.noun("local action help").to_string())
    }

    /// `items` joined as a list is said: "a", "a and b", "a, b and c".
    pub fn and_list(items: &[String]) -> String {
        match items {
            [] => String::new(),
            [one] => one.clone(),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
        }
    }

    use crate::surface::Words;
    use patina_host::surface::ModifierClass;
}

#[cfg(test)]
#[path = "../tests/src/diag_test.rs"]
mod tests;
