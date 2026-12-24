//! A prebuilt test binary finds its checkout when it runs, not from the path it was built under.
//!
//! CI builds the conformance and e2e binaries in one job and runs them in others, on runners whose
//! checkouts live at different paths. `env!("CARGO_MANIFEST_DIR")` freezes the build job's path
//! into the binary, so a test that reads a fixture through it fails exactly on the runners whose
//! checkout is elsewhere.

use std::path::Path;

#[test]
fn the_checkout_is_the_directory_the_test_runs_in() {
    let root = Path::new(krusty::toolchain::checkout_root());
    assert!(root.join("kotlin-versions").is_file());
    assert!(root.join("tests/box_regressions").is_dir());
    assert_eq!(
        root.canonicalize().unwrap(),
        std::env::current_dir()
            .unwrap()
            .ancestors()
            .find(|path| path.join("kotlin-versions").is_file())
            .unwrap()
            .canonicalize()
            .unwrap()
    );
}
