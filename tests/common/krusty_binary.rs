//! On-demand location and building of the `krusty-cli` batch compiler binary for integration tests.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Locate the batch CLI built from the separate `krusty-cli` workspace package.
///
/// The canonical test runner builds it before starting the suite. A direct `cargo test -p krusty`
/// may not, so build it once on demand in the test profile rather than coupling the compiler crate
/// back to the executable package.
pub fn krusty_binary() -> PathBuf {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    BINARY
        .get_or_init(|| {
            if let Some(path) = std::env::var_os("KRUSTY_BIN") {
                return PathBuf::from(path);
            }

            let profile_dir = current_profile_dir();
            let binary = profile_dir.join(format!("krusty{}", std::env::consts::EXE_SUFFIX));
            let profile = profile_dir
                .file_name()
                .and_then(|name| name.to_str())
                .expect("target profile directory must be UTF-8");
            let mut build = Command::new(env!("CARGO"));
            build.args(["build", "-p", "krusty-cli"]);
            if profile != "debug" {
                build.args(["--profile", profile]);
            }
            let status = build
                .current_dir(krusty::toolchain::checkout_root())
                .status()
                .expect("build krusty-cli");
            assert!(status.success(), "failed to build krusty-cli");
            assert!(
                binary.is_file(),
                "krusty-cli did not produce {}",
                binary.display()
            );
            binary
        })
        .clone()
}

fn current_profile_dir() -> PathBuf {
    let current = std::env::current_exe().expect("locate current test executable");
    // Cargo sets `CARGO_TARGET_TMPDIR` to `<target>/tmp` for integration tests even when
    // `target/` already existed (e.g. from `target/cache`) and has no `CACHEDIR.TAG`.
    let target_dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .expect("CARGO_TARGET_TMPDIR must be under the target directory");
    profile_dir_in(target_dir, &current).expect("test executable must be under target/<profile>")
}

fn profile_dir_in(target_dir: &Path, executable: &Path) -> Option<PathBuf> {
    let first_under = |base: &Path, path: &Path| -> Option<PathBuf> {
        let relative = path.strip_prefix(base).ok()?;
        let profile = relative.components().next()?;
        Some(base.join(profile))
    };
    first_under(target_dir, executable).or_else(|| {
        let target = target_dir.canonicalize().ok()?;
        let exe = executable.canonicalize().ok()?;
        first_under(&target, &exe)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_classic_deps_profile_without_cachedir_tag() {
        let target = Path::new("/tmp/precreated-target");
        let exe = Path::new("/tmp/precreated-target/gate/deps/e2e-0123456789abcdef");
        assert_eq!(
            profile_dir_in(target, exe),
            Some(PathBuf::from("/tmp/precreated-target/gate"))
        );
    }

    #[test]
    fn resolves_build_dir_profile_without_cachedir_tag() {
        let target = Path::new("/tmp/precreated-target");
        let exe = Path::new(
            "/tmp/precreated-target/debug/build/krusty/0123456789abcdef/out/e2e-fedcba9876543210",
        );
        assert_eq!(
            profile_dir_in(target, exe),
            Some(PathBuf::from("/tmp/precreated-target/debug"))
        );
    }

    #[test]
    fn rejects_executable_outside_target_dir() {
        let target = Path::new("/tmp/precreated-target");
        let exe = Path::new("/tmp/other-dir/gate/deps/e2e-0123456789abcdef");
        assert_eq!(profile_dir_in(target, exe), None);
    }

    #[test]
    fn the_running_test_executable_is_in_its_profile_or_outside_the_target_directory() {
        // The CI runner copies the prebuilt test binary out of the target directory, where there
        // is no profile to find; a binary run in place sits under `target/<profile>`.
        let target_dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .parent()
            .expect("CARGO_TARGET_TMPDIR has a parent");
        let executable = std::env::current_exe().expect("locate current test executable");
        match profile_dir_in(target_dir, &executable) {
            Some(profile_dir) => {
                assert_eq!(profile_dir.parent(), Some(target_dir));
                let profile_name = profile_dir
                    .file_name()
                    .and_then(|name| name.to_str())
                    .expect("profile directory name is UTF-8");
                assert!(!profile_name.is_empty());
            }
            None => {
                let in_target = |base: &Path| {
                    base.canonicalize()
                        .ok()
                        .zip(executable.canonicalize().ok())
                        .is_some_and(|(base, executable)| executable.starts_with(base))
                };
                assert!(
                    !in_target(target_dir),
                    "{} is inside the target directory but not under a profile",
                    executable.display()
                );
            }
        }
    }
}
