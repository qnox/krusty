//! A prebuilt test binary finds its checkout when it runs, not from the path it was built under.
//!
//! CI builds the conformance and e2e binaries in one job and runs them in others, on runners whose
//! checkouts live at different paths. the compile-time manifest-directory macro freezes the build job's path
//! into the binary, so a test that reads a fixture through it fails exactly on the runners whose
//! checkout is elsewhere.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_sources(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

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

#[test]
fn no_prebuilt_test_binary_freezes_the_build_path() {
    let needle = format!("env!(\"{}\")", "CARGO_MANIFEST_DIR");
    let root = Path::new(krusty::toolchain::checkout_root());
    let mut sources = Vec::new();
    rust_sources(&root.join("tests"), &mut sources);
    let frozen: Vec<String> = sources
        .iter()
        .filter(|path| fs::read_to_string(path).unwrap().contains(&needle))
        .map(|path| path.strip_prefix(root).unwrap().display().to_string())
        .collect();
    assert_eq!(frozen, Vec::<String>::new());
}
