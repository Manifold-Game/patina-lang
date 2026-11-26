use super::*;

#[test]
fn the_sdk_is_read_from_the_version_line() {
    assert_eq!(
        sdk_of("cargo-mod 0.2.0 (SDK 0.2, engine 583b1dac54ab)").as_deref(),
        Some("0.2")
    );
    assert_eq!(sdk_of("cargo-mod 0.2.0 (SDK 0.2)").as_deref(), Some("0.2"));
    assert_eq!(sdk_of("cargo-mod 0.2.0"), None);
    assert_eq!(sdk_of("cargo-mod 0.2.0 (SDK )"), None);
}

#[test]
fn a_contract_version_gives_its_track() {
    assert_eq!(track_of("0.2.0").as_deref(), Some("0.2"));
    assert_eq!(track_of("0.2").as_deref(), Some("0.2"));
    assert_eq!(track_of("1.4.7").as_deref(), Some("1.4"));
    assert_eq!(track_of("0"), None);
    assert_eq!(track_of("x.2.0"), None);
}
