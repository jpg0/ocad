use kernel_host::backends::{self, Backend};

#[test]
fn the_default_backend_is_the_one_this_build_prefers() {
    let available = backends::available();
    let default = backends::default_backend();
    assert!(
        available.contains(&default),
        "the default backend {default:?} is not compiled in: {available:?}"
    );
    if available.contains(&Backend::Occt) {
        assert_eq!(default, Backend::Occt);
    } else {
        assert_eq!(default, Backend::Vcad);
    }
}
