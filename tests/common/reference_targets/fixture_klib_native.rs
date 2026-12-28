//! Native test-input KLIBs built from their readable sources by the oldest supported
//! kotlinc-native, so no archive is committed. The producer is
//! `krusty_test_support::fixture_klib`; the archive is recorded under the shared reference archive
//! like any kotlinc-native observation, so the permit that bounds live Native compiles covers it.

use krusty::compilation_target::CompilationTarget;
use krusty_test_support::fixture_klib::{self, ProgramLibrary};
use std::collections::BTreeMap;

/// The `owner` and `caller` archives of a Native whole-program fixture, built by the oldest
/// supported kotlinc-native so every supported one reads them. Recorded like any other
/// kotlinc-native observation, under the shared permit.
fn native_program_klibs(libraries: &[ProgramLibrary<'_>]) -> BTreeMap<String, Vec<u8>> {
    let release = fixture_klib::oldest_release();
    let mut sources = Vec::new();
    let mut args = vec![format!("-Xfixture-release={release}")];
    for library in libraries {
        args.push(format!(
            "{}:{}:{}",
            library.archive,
            library.module,
            library.compiled_against.join(",")
        ));
        for (file, text) in library.sources {
            sources.push((format!("{}/{file}", library.archive), *text));
        }
    }
    let keyed = sources
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect::<Vec<_>>();
    crate::reference_recording_support::recorded(
        CompilationTarget::Native,
        "fixture-klib-program",
        &keyed,
        &args,
        |_| {
            let root = fixture_klib::kotlin_native_root(&release)?;
            Some(
                fixture_klib::program_libraries(
                    fixture_klib::Producer::Native { root: &root },
                    libraries,
                )
                .unwrap_or_else(|error| panic!("Kotlin/Native {release} fixture: {error}")),
            )
        },
    )
    .unwrap_or_else(|| panic!("Kotlin/Native {release} is not provisioned"))
}

/// The `owner` and `caller` archives of `tests/fixtures/klib_whole_program_link/native`.
pub fn native_whole_program_link() -> BTreeMap<String, Vec<u8>> {
    native_program_klibs(&fixture_klib::native_whole_program_link_libraries())
}

/// The `owner` and `caller` archives of `tests/fixtures/klib_whole_program_inheritance/native`.
pub fn native_whole_program_inheritance() -> BTreeMap<String, Vec<u8>> {
    native_program_klibs(&fixture_klib::native_whole_program_inheritance_libraries())
}

/// The packed library `kotlinc-native` of Kotlin `release` produces from `sources` (file name,
/// text) with `arguments`, named `name`, recorded like any kotlinc-native observation and written
/// to a new scratch directory. Returns the archive's path.
pub fn native_library_klib(
    release: &str,
    name: &str,
    arguments: &[&str],
    sources: &[(&str, &str)],
) -> std::path::PathBuf {
    let mut args = vec![
        format!("-Xfixture-release={release}"),
        format!("-module-name={name}"),
    ];
    args.extend(arguments.iter().map(|argument| (*argument).to_owned()));
    let mut files = crate::reference_recording_support::recorded(
        CompilationTarget::Native,
        "fixture-klib",
        sources,
        &args,
        |_| {
            let root = fixture_klib::kotlin_native_root(release)?;
            let archive = fixture_klib::native_library(&root, name, arguments, sources)
                .unwrap_or_else(|error| panic!("Kotlin/Native {release} fixture {name}: {error}"));
            Some(BTreeMap::from([("klib".to_owned(), archive)]))
        },
    )
    .unwrap_or_else(|| panic!("Kotlin/Native {release} is not provisioned for {name}"));
    let directory = crate::common::scratch_dir().expect("allocate a fixture KLIB directory");
    let path = directory.join(format!("{name}.klib"));
    std::fs::write(
        &path,
        files.remove("klib").expect("a recorded fixture KLIB"),
    )
    .expect("write a fixture KLIB");
    path
}
