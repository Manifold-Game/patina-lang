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
    module.extend(custom("host.debug", &[7; 200]));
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
        &b"host.debug"[..],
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
    let stripped = shipped(&component, Some("host.debug")).unwrap();
    assert!(!find(&stripped, b"host.debug"));
    assert!(!find(&stripped, &[7; 200]), "the debug section's data");
    assert!(!find(&stripped, &[9; 300]), "the names");
    for kept in [&b"producers"[..], b"patina:reload-shape", b"early"] {
        assert!(find(&stripped, kept), "{}", String::from_utf8_lossy(kept));
    }
    let names_only = without_names(&component).unwrap();
    assert_eq!(shipped(&component, None).unwrap(), names_only);
    // The names gone, then the debug section (id, two-byte size, name, data), and
    // the module, under 128 bytes now, takes one byte less to give its size.
    assert_eq!(
        names_only.len() - stripped.len(),
        (1 + 2 + 1 + 10 + 200) + 1
    );
}
