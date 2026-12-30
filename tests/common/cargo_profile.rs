//! Which Cargo profile built the running test binary, read from where Cargo put it.

use std::path::Path;

/// The profile directory (`target/<profile>`) above a test executable. Cargo places a test binary in
/// `<profile>/deps/`, or in `<profile>/build/<package>/<hash>/out/` under its newer build layout.
pub(crate) fn profile_directory(executable: &Path) -> Option<&Path> {
    executable
        .ancestors()
        .skip(1)
        .find(|directory| {
            directory
                .file_name()
                .is_some_and(|name| name == "deps" || name == "build")
        })
        .and_then(Path::parent)
}

#[test]
fn the_profile_is_above_the_deps_directory() {
    assert_eq!(
        profile_directory(Path::new("/w/target/gate/deps/e2e-0123")),
        Some(Path::new("/w/target/gate")),
    );
}

#[test]
fn the_profile_is_above_the_per_package_build_directory() {
    assert_eq!(
        profile_directory(Path::new(
            "/w/target/gate/build/krusty/8ec2342ae0f7170a/out/e2e-8ec2342ae0f7170a"
        )),
        Some(Path::new("/w/target/gate")),
    );
}

#[test]
fn an_executable_outside_a_target_directory_has_no_profile() {
    assert_eq!(profile_directory(Path::new("/opt/bin/e2e")), None);
}
