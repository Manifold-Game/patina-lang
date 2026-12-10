//! The names `Spell` writes: `#[wire(rename = "…")]`, else the Rust name (a
//! variant's in snake case).

use syn::{Attribute, Ident, LitStr};

/// The `rename` of `attrs`' `#[wire(…)]`, if any.
pub fn renamed(attrs: &[Attribute]) -> syn::Result<Option<String>> {
    let mut out = None;
    for attr in attrs.iter().filter(|a| a.path().is_ident("wire")) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename") {
                let lit: LitStr = meta.value()?.parse()?;
                out = Some(lit.value());
                Ok(())
            } else {
                Err(meta.error("patina-wire knows only `#[wire(rename = \"…\")]`"))
            }
        })?;
    }
    Ok(out)
}

/// An identifier as written, without a raw identifier's `r#`.
pub fn plain(ident: &Ident) -> String {
    let s = ident.to_string();
    s.strip_prefix("r#").map(String::from).unwrap_or(s)
}

/// `TooPoor` as `too_poor`, `HTTPError` as `http_error`: an underscore before an
/// upper-case letter that follows a lower-case letter or a digit, or that starts a
/// word after a run of capitals.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if c.is_uppercase() {
            let prev = i.checked_sub(1).map(|j| chars[j]);
            let next = chars.get(i + 1);
            let starts_word = match prev {
                Some(p) if p.is_lowercase() || p.is_ascii_digit() => true,
                Some(p) if p.is_uppercase() => next.is_some_and(|n| n.is_lowercase()),
                _ => false,
            };
            if starts_word && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(*c);
        }
    }
    out
}
