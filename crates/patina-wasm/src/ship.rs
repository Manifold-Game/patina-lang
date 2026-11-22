//! A component as it is shipped: without its names.
//!
//! A build names every function twice over: the core module's `name` section and
//! the component's `component-name`. They are about a fifth of a mod and nothing
//! reads them but a backtrace in the engine's log: a script problem's file and
//! line come from `manifold.debug`, which stays, as does `patina:reload-shape`.
//! `patina build --ship` writes a component through [`without_names`]; `build`
//! and `watch` keep the names, which make a trap in a log readable.
//!
//! `patina publish --strip-debug` ships [`shipped`] with `strip_debug`: the
//! `manifold.debug` section goes too, so a release keeps no file names or lines
//! (dec:1790-1791); its errors name a function and an offset, not a line.

/// A LEB128 `u32` at `at`: its value and where it ends.
fn leb(bytes: &[u8], mut at: usize) -> Result<(u32, usize), String> {
    let (mut v, mut shift) = (0u32, 0);
    loop {
        let b = *bytes.get(at).ok_or("a section's size runs off the end")?;
        at += 1;
        v |= u32::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok((v, at));
        }
        shift += 7;
        if shift > 28 {
            return Err("a section's size is not a u32".into());
        }
    }
}

fn write_leb(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// The name of the custom section whose payload is `payload`.
fn custom_name(payload: &[u8]) -> Result<&[u8], String> {
    let (len, at) = leb(payload, 0)?;
    payload
        .get(at..at + len as usize)
        .ok_or_else(|| "a custom section's name runs off the end".to_string())
}

/// Given a section's id and payload: the payload to write in its place, if it is
/// to be changed.
type Rewrite<'a> = &'a dyn Fn(u8, &[u8]) -> Result<Option<Vec<u8>>, String>;

/// The sections of a module or a component (`bytes`, after its eight-byte
/// header), copied to `out` but for the custom sections named in `drop`; `inner`
/// rewrites the payload of a section it knows how to look into.
fn sections(
    bytes: &[u8],
    drop: &[&[u8]],
    inner: Rewrite<'_>,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    out.extend_from_slice(bytes.get(..8).ok_or("shorter than a header")?);
    let mut at = 8;
    while at < bytes.len() {
        let id = bytes[at];
        let (size, start) = leb(bytes, at + 1)?;
        let end = start + size as usize;
        let payload = bytes.get(start..end).ok_or("a section runs off the end")?;
        if id == 0 && drop.contains(&custom_name(payload)?) {
            at = end;
            continue;
        }
        match inner(id, payload)? {
            Some(new) => {
                out.push(id);
                write_leb(new.len() as u32, out);
                out.extend_from_slice(&new);
            }
            None => out.extend_from_slice(&bytes[at..end]),
        }
        at = end;
    }
    Ok(())
}

/// A component section that holds a core module.
const CORE_MODULE: u8 = 1;

/// `component` without its `component-name` section and without the `name`
/// section of each core module in it. Everything else is byte for byte what it
/// was.
pub fn without_names(component: &[u8]) -> Result<Vec<u8>, String> {
    shipped(component, false)
}

/// `component` as it is shipped: [`without_names`], and with `strip_debug` without
/// each core module's `manifold.debug` section either (`patina publish
/// --strip-debug`). Everything else is byte for byte what it was.
pub fn shipped(component: &[u8], strip_debug: bool) -> Result<Vec<u8>, String> {
    let in_module: &[&[u8]] = if strip_debug {
        &[b"name", crate::debug::SECTION.as_bytes()]
    } else {
        &[b"name"]
    };
    let mut out = Vec::with_capacity(component.len());
    sections(
        component,
        &[b"component-name"],
        &|id, payload| {
            if id != CORE_MODULE {
                return Ok(None);
            }
            let mut module = Vec::with_capacity(payload.len());
            sections(payload, in_module, &|_, _| Ok(None), &mut module)?;
            Ok(Some(module))
        },
        &mut out,
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(name: &str, data: &[u8]) -> Vec<u8> {
        let mut payload = Vec::new();
        write_leb(name.len() as u32, &mut payload);
        payload.extend_from_slice(name.as_bytes());
        payload.extend_from_slice(data);
        let mut out = vec![0];
        write_leb(payload.len() as u32, &mut out);
        out.extend(payload);
        out
    }

    /// A component of one core module, with a debug section, names and the rest.
    fn sample() -> Vec<u8> {
        let mut module = b"\0asm\x01\0\0\0".to_vec();
        // A type section with nothing in it, long enough for a two-byte size.
        module.extend([1, 1, 0]);
        module.extend(custom("manifold.debug", &[7; 200]));
        module.extend(custom("name", &[9; 300]));
        module.extend(custom("producers", b"p"));
        let mut component = b"\0asm\x0d\0\x01\0".to_vec();
        component.extend(custom("early", b"e"));
        component.push(CORE_MODULE);
        write_leb(module.len() as u32, &mut component);
        component.extend(&module);
        component.extend(custom("component-name", &[3; 150]));
        component.extend(custom("patina:reload-shape", b"shape"));
        component
    }

    fn find(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn the_names_go_and_the_rest_stays() {
        let component = sample();
        let shipped = without_names(&component).unwrap();
        assert!(!find(&shipped, b"component-name"));
        assert!(!find(&shipped, &[9; 300]), "the core module's names");
        for kept in [
            &b"manifold.debug"[..],
            b"producers",
            b"patina:reload-shape",
            b"early",
        ] {
            assert!(find(&shipped, kept), "{}", String::from_utf8_lossy(kept));
        }
        // Each section that went: its id, its size (two bytes), its name's length
        // and name, its data.
        assert_eq!(
            component.len() - shipped.len(),
            (1 + 2 + 1 + 4 + 300) + (1 + 2 + 1 + 14 + 150)
        );
        // Stripping again changes nothing.
        assert_eq!(without_names(&shipped).unwrap(), shipped);
    }

    /// `patina publish --strip-debug` (dec:1790-1791): the debug section goes with
    /// the names; the rest stays.
    #[test]
    fn strip_debug_takes_the_debug_section_too() {
        let component = sample();
        let stripped = shipped(&component, true).unwrap();
        assert!(!find(&stripped, b"manifold.debug"));
        assert!(!find(&stripped, &[7; 200]), "the debug section's data");
        assert!(!find(&stripped, &[9; 300]), "the names");
        for kept in [&b"producers"[..], b"patina:reload-shape", b"early"] {
            assert!(find(&stripped, kept), "{}", String::from_utf8_lossy(kept));
        }
        let names_only = without_names(&component).unwrap();
        assert_eq!(shipped(&component, false).unwrap(), names_only);
        // The names gone, then the debug section (id, two-byte size, name, data), and
        // the module, under 128 bytes now, takes one byte less to give its size.
        assert_eq!(
            names_only.len() - stripped.len(),
            (1 + 2 + 1 + 14 + 200) + 1
        );
    }
}
