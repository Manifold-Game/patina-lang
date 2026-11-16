//! A block type's definition, read for the checker [B1, B2]: its key, its stored
//! properties, the values it gives its script's settings, and its traits. The file
//! is the engine's block RON (`Block(name: …, properties: [ … ], settings: { … },
//! traits: { … }, …)`); every other field is the engine's to read, and is left
//! alone here, so a definition the compiler reads may still be one the engine
//! refuses (the example corpus's are written in the design's form).
//!
//! A mod's blocks are the files its `data/declarations/blocks.ron` lists under
//! `assets/` (`["blocks/nightbloom.ron", …]`), as the engine reads them.

use patina_sema::blocks::{BlockDef, PropDef, PropKind, SettingValue};
use patina_syntax::TextRange;

use crate::ron::{self, Tok, Token};

/// The paths a mod's `data/declarations/blocks.ron` lists, each under `assets/`.
pub fn declared(text: &str) -> Vec<String> {
    ron::tokens(text)
        .iter()
        .filter(|t| t.depth == 1 && t.outer == Some('['))
        .filter_map(|t| t.text().map(|s| format!("assets/{s}")))
        .collect()
}

fn range(start: usize, end: usize) -> TextRange {
    TextRange::new(start as u32, end as u32)
}

/// The definition in `text` (the file `file`, as the mod names it), or `None` when
/// it names no block (`name: "…"` at its top).
pub fn read(file: &str, text: &str) -> Option<BlockDef> {
    let toks = ron::tokens(text);
    // A field of the definition itself: `field:` one bracket in.
    let field = |name: &str| {
        toks.windows(2)
            .position(|w| w[0].depth == 1 && w[0].ident(name) && w[1].punct(':'))
            .map(|i| i + 2)
    };
    let key_at = field("name")?;
    let key_tok = toks.get(key_at)?;
    let key = key_tok.text()?.to_string();
    let mut def = BlockDef {
        key,
        file: file.to_string(),
        key_range: range(key_tok.start, key_tok.end),
        properties: Vec::new(),
        add_at: None,
        has_properties: false,
        needs_comma: false,
        settings: Vec::new(),
        traits: Vec::new(),
    };
    if let Some(at) = field("properties") {
        def.has_properties = true;
        properties(text, &toks, at, &mut def);
    } else {
        // No list: one is written before the definition's closing parenthesis,
        // after a `,` if the field before it has none.
        if let Some(close) = toks.iter().rposition(|t| t.depth == 0 && t.punct(')')) {
            def.add_at = Some(toks[close].start as u32);
            def.needs_comma =
                close > 0 && !toks[close - 1].punct(',') && !toks[close - 1].punct('(');
        }
    }
    if let Some(at) = field("settings") {
        def.settings = settings(text, &toks, at);
    }
    if let Some(at) = field("traits") {
        def.traits = map_keys(&toks, at);
    }
    Some(def)
}

/// The tokens of the bracketed value starting at `at` (its opening bracket
/// included), up to and including its closing one.
fn bracketed(toks: &[Token], at: usize) -> &[Token] {
    let Some(open) = toks.get(at) else {
        return &[];
    };
    let depth = open.depth;
    let end = toks[at + 1..]
        .iter()
        .position(|t| t.depth == depth && matches!(t.tok, Tok::Punct(')' | ']' | '}')))
        .map_or(toks.len(), |i| at + 1 + i + 1);
    &toks[at..end]
}

fn properties(text: &str, toks: &[Token], at: usize, def: &mut BlockDef) {
    let list = bracketed(toks, at);
    let Some(open) = list.first() else { return };
    if !open.punct('[') {
        return;
    }
    let inner = open.depth + 1;
    // Each entry: `(` one bracket into the list, to its `)`.
    let mut i = 1;
    let mut after_last = open.end;
    let mut needs_comma = false;
    while i < list.len() {
        let t = &list[i];
        if t.depth == inner && t.punct('(') {
            let entry = bracketed(list, i);
            if let Some(p) = property(text, entry) {
                def.properties.push(p);
            }
            let close = entry.last().map_or(t.end, |c| c.end);
            after_last = close;
            needs_comma = true;
            i += entry.len();
            if list
                .get(i)
                .is_some_and(|c| c.depth == inner && c.punct(','))
            {
                after_last = list[i].end;
                needs_comma = false;
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    def.add_at = Some(after_last as u32);
    def.needs_comma = needs_comma;
}

/// One `(name: "stage", kind: Int(min: 0, max: 4), default: 0)`.
fn property(text: &str, entry: &[Token]) -> Option<PropDef> {
    let open = entry.first()?;
    let depth = open.depth + 1;
    let field = |name: &str| {
        entry
            .windows(2)
            .position(|w| w[0].depth == depth && w[0].ident(name) && w[1].punct(':'))
            .map(|i| i + 2)
    };
    let name = entry.get(field("name")?)?.text()?.to_string();
    let k = field("kind")?;
    let kind = match &entry.get(k)?.tok {
        Tok::Ident(n) if n == "Bool" => PropKind::Bool,
        Tok::Ident(n) if n == "Int" => {
            let args = bracketed(entry, k + 1);
            let number = |name: &str| {
                let at = args
                    .windows(2)
                    .position(|w| w[0].ident(name) && w[1].punct(':'))?
                    + 2;
                let neg = args.get(at)?.punct('-');
                let t = args.get(at + usize::from(neg))?;
                let n: i64 = text.get(t.start..t.end)?.replace('_', "").parse().ok()?;
                Some(if neg { -n } else { n })
            };
            PropKind::Int {
                min: number("min")?,
                max: number("max")?,
            }
        }
        Tok::Ident(n) if n == "Enum" => PropKind::Enum(
            bracketed(entry, k + 1)
                .iter()
                .filter_map(|t| t.text().map(str::to_string))
                .collect(),
        ),
        _ => return None,
    };
    let default = field("default")
        .and_then(|d| value_text(text, entry, d))
        .map(|(v, _)| v)
        .unwrap_or_default();
    let close = entry.last()?;
    Some(PropDef {
        name,
        kind,
        default,
        range: range(open.start, close.end),
    })
}

/// The text of the value starting at `at`, up to the next `,` or closing bracket
/// at its depth, and where it stands (a string's quotes included).
fn value_text(text: &str, toks: &[Token], at: usize) -> Option<(String, TextRange)> {
    let first = toks.get(at)?;
    let depth = first.depth;
    let mut last = first;
    let mut i = at;
    while let Some(t) = toks.get(i) {
        if t.depth == depth && (t.punct(',') || matches!(t.tok, Tok::Punct(')' | ']' | '}'))) {
            break;
        }
        if t.depth < depth {
            break;
        }
        last = t;
        i += 1;
    }
    let quote = |t: &Token| usize::from(matches!(t.tok, Tok::Str(_)));
    let start = first.start - quote(first);
    let end = last.end + quote(last);
    Some((text.get(start..end)?.to_string(), range(start, end)))
}

/// `settings: { "grow_time": 480.0, … }`.
fn settings(text: &str, toks: &[Token], at: usize) -> Vec<SettingValue> {
    let map = bracketed(toks, at);
    let Some(open) = map.first().filter(|t| t.punct('{')) else {
        return Vec::new();
    };
    let inner = open.depth + 1;
    let mut out = Vec::new();
    for (i, t) in map.iter().enumerate() {
        if t.depth != inner || !map.get(i + 1).is_some_and(|c| c.punct(':')) {
            continue;
        }
        let Some(name) = t.text() else { continue };
        if let Some((value, value_range)) = value_text(text, map, i + 2) {
            out.push(SettingValue {
                name: name.to_string(),
                value,
                name_range: range(t.start, t.end),
                value_range,
            });
        }
    }
    out
}

/// The string keys of `{ "manifold:usable": true, … }`.
fn map_keys(toks: &[Token], at: usize) -> Vec<String> {
    let map = bracketed(toks, at);
    let Some(open) = map.first().filter(|t| t.punct('{')) else {
        return Vec::new();
    };
    let inner = open.depth + 1;
    map.iter()
        .enumerate()
        .filter(|(i, t)| t.depth == inner && map.get(i + 1).is_some_and(|c| c.punct(':')))
        .filter_map(|(_, t)| t.text().map(str::to_string))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHTBLOOM: &str =
        include_str!("../../../examples/scripts/06-crops/nightbloom.block.ron");

    #[test]
    fn the_examples_definition_is_read() {
        let d = read("nightbloom.block.ron", NIGHTBLOOM).unwrap();
        assert_eq!(d.key, "game:nightbloom");
        assert_eq!(d.local_name(), "nightbloom");
        assert_eq!(
            &NIGHTBLOOM[d.key_range.start as usize..d.key_range.end as usize],
            "game:nightbloom"
        );
        assert_eq!(d.properties.len(), 1);
        let p = &d.properties[0];
        assert_eq!(p.name, "stage");
        assert_eq!(p.kind, PropKind::Int { min: 0, max: 4 });
        assert_eq!(p.default, "0");
        assert_eq!(
            &NIGHTBLOOM[p.range.start as usize..p.range.end as usize],
            "(name: \"stage\", kind: Int(min: 0, max: 4), default: 0)"
        );
        // A new property goes after the last one's comma.
        let at = d.add_at.unwrap() as usize;
        assert!(
            NIGHTBLOOM[..at].ends_with("default: 0),"),
            "{}",
            &NIGHTBLOOM[..at]
        );
        assert!(d.has_properties && !d.needs_comma);
        assert!(d.settings.is_empty() && d.traits.is_empty());
    }

    #[test]
    fn every_kind_settings_and_traits() {
        let text = r#"Block(
    name: "m:lamp",
    textures: All("m:lamp"),
    properties: [
        (name: "lit", kind: Bool, default: false),
        (name: "level", kind: Int(min: -2, max: 1_000), default: "3"),
        (name: "colour", kind: Enum(["red", "green"]), default: "red")
    ],
    settings: { "grow_time": 480.0, "petal": "m:petal", "loud": true },
    traits: { "manifold:usable": true, "m:hot": 2.0 },
)"#;
        let d = read("assets/blocks/lamp.ron", text).unwrap();
        let kinds: Vec<&PropKind> = d.properties.iter().map(|p| &p.kind).collect();
        assert_eq!(
            kinds,
            [
                &PropKind::Bool,
                &PropKind::Int { min: -2, max: 1000 },
                &PropKind::Enum(vec!["red".into(), "green".into()])
            ]
        );
        assert_eq!(d.properties[1].default, "\"3\"");
        // No comma after the last entry: the fix adds one.
        let at = d.add_at.unwrap() as usize;
        assert!(text[..at].ends_with("default: \"red\")"));
        assert!(d.needs_comma);
        let settings: Vec<(&str, &str)> = d
            .settings
            .iter()
            .map(|s| (s.name.as_str(), s.value.as_str()))
            .collect();
        assert_eq!(
            settings,
            [
                ("grow_time", "480.0"),
                ("petal", "\"m:petal\""),
                ("loud", "true")
            ]
        );
        let s = &d.settings[1];
        assert_eq!(
            &text[s.value_range.start as usize..s.value_range.end as usize],
            "\"m:petal\""
        );
        assert_eq!(d.traits, ["manifold:usable", "m:hot"]);
        assert_eq!(d.file_name(), "lamp.ron");
    }

    #[test]
    fn a_definition_with_no_properties_gets_a_list_before_its_end() {
        let text = "Block(\n    name: \"m:rock\",\n    textures: All(\"m:rock\"),\n)\n";
        let d = read("rock.ron", text).unwrap();
        assert!(!d.has_properties && d.properties.is_empty());
        assert_eq!(&text[d.add_at.unwrap() as usize..], ")\n");
        assert!(!d.needs_comma);
        let bare = read("rock.ron", "Block(name: \"m:rock\")").unwrap();
        assert!(bare.needs_comma);
    }

    #[test]
    fn what_names_no_block_is_none() {
        assert!(read("x.ron", "ItemKind(id: \"m:x\")").is_none());
        assert!(read("x.ron", "").is_none());
    }

    #[test]
    fn the_declared_list_is_under_assets() {
        assert_eq!(
            declared("[\"blocks/stone.ron\", \"blocks/grass.ron\"]\n"),
            ["assets/blocks/stone.ron", "assets/blocks/grass.ron"]
        );
    }
}
