use super::{CORE_CODES, CodeInfo, check_codes};
use crate::dialect::{Dialect, HostProfile, data_only};

struct Host(HostProfile);

impl Dialect for Host {
    fn profile(&self) -> &HostProfile {
        &self.0
    }
}

const fn info(code: &'static str) -> CodeInfo {
    CodeInfo { code, summary: "" }
}

#[test]
fn the_core_codes_are_sorted_and_the_data_only_host_has_none() {
    assert!(CORE_CODES.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(check_codes(data_only()), Ok(()));
}

#[test]
fn a_host_code_is_declared_once_and_never_the_cores() {
    static CODES: [CodeInfo; 3] = [info("P9990"), info("P9990"), info("P0201")];
    let host = Host(HostProfile {
        name: "toy",
        codes: &CODES,
        borrows: &["P9991"],
    });
    let err = check_codes(&host).unwrap_err();
    assert!(err.contains("P9990 is declared twice"), "{err}");
    assert!(err.contains("P0201 is the core's"), "{err}");
    assert!(
        err.contains("P9991 is borrowed but isn't the core's"),
        "{err}"
    );
}
