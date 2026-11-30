use super::*;

#[test]
fn a_custom_section_is_read_back_and_only_from_the_component_itself() {
    // An empty component: the magic number, version 13, layer 1.
    let empty = vec![0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];
    assert_eq!(custom_section(&empty, "patina:x"), None);
    let long = "y".repeat(300);
    let one = with_custom_section(empty.clone(), "patina:x", long.as_bytes());
    assert_eq!(custom_section(&one, "patina:x"), Some(long.into_bytes()));
    assert_eq!(custom_section(&one, "patina:other"), None);
    // Written again, the newer one is the one read.
    let two = with_custom_section(one, "patina:x", b"new");
    assert_eq!(custom_section(&two, "patina:x"), Some(b"new".to_vec()));
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&two)
        .expect("still a component");
    assert_eq!(custom_section(b"not wasm", "patina:x"), None);
}
