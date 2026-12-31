//! Every krusty task of a build sends its command line to one `krusty command-server` process,
//! so that what one task reads of the classpath the next does not read again.

use super::compiler_slice::write_compiler_slice;
use super::*;

const TASKS: [&str; 2] = [":compiler:util:classes", ":compiler:util:testClasses"];

/// The working directory of each command server the recording proxy has started for `fixture`.
fn server_directories(fixture: &IntegrationFixture) -> Vec<String> {
    std::fs::read_to_string(fixture.root.join(SERVER_STARTS))
        .map(|log| log.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// What a build script prints before the directory a relative path resolves in: the one the
/// Kotlin Gradle plugin makes a relative path argument absolute against.
const RESOLVES_IN: &str = "relative paths resolve in ";

#[test]
#[ignore = "downloads Gradle and the Kotlin Gradle plugin"]
fn one_krusty_process_serves_every_task_of_a_build() {
    let fixture = IntegrationFixture::new("krusty-shared-compiler", write_compiler_slice);
    let script = fixture.root.join("build.gradle.kts");
    let mut source = std::fs::read_to_string(&script).expect("build.gradle.kts");
    source.push_str(&format!(
        "\nprintln(\"{RESOLVES_IN}\" + java.io.File(\"\").absolutePath)\n"
    ));
    std::fs::write(&script, source).expect("print the directory");

    let output = fixture
        .build()
        .tasks(TASKS)
        .run_output()
        .unwrap_or_else(|error| panic!("{error}"));

    // Three modules: a support check, a classpath fingerprint and a compile each.
    let compiles = invocations(&read_invocation_log(&fixture.log).expect("invocation log"));
    assert_eq!(compiles.len(), 3, "{compiles:?}");
    let fingerprints =
        invocations(&read_invocation_log(&fixture.fingerprints).expect("fingerprint log"));
    assert_eq!(fingerprints.len(), 3, "{fingerprints:?}");
    // One process, in the directory relative paths resolve in: no project's own.
    let directory = output
        .lines()
        .find_map(|line| line.strip_prefix(RESOLVES_IN))
        .unwrap_or_else(|| panic!("{output}"));
    assert_eq!(server_directories(&fixture), [directory]);
    assert_ne!(std::path::Path::new(directory), fixture.root);

    let _ = std::fs::remove_dir_all(&fixture.root);
}

/// A compile that ends the shared process fails no module: it is run again in a process of its
/// own, and the next command line starts a new shared process.
#[test]
#[ignore = "downloads Gradle and the Kotlin Gradle plugin"]
fn a_compile_that_ends_the_shared_process_is_run_again_on_its_own() {
    let fixture = IntegrationFixture::new("krusty-ended-compiler", write_compiler_slice);
    std::fs::write(fixture.root.join(END_SERVER), "").expect("end the server in each compile");

    let output = fixture
        .build()
        .tasks(TASKS)
        .run_output()
        .unwrap_or_else(|error| panic!("{error}"));

    assert_eq!(
        output
            .lines()
            .filter(|line| line.starts_with("krusty: task '"))
            .collect::<Vec<_>>(),
        Vec::<&str>::new(),
        "{output}"
    );
    // Each module's compile ran twice: in the shared process, then on its own.
    let compiles = invocations(&read_invocation_log(&fixture.log).expect("invocation log"));
    assert_eq!(compiles.len(), 6, "{compiles:?}");
    for (ended, alone) in compiles
        .iter()
        .step_by(2)
        .zip(compiles.iter().skip(1).step_by(2))
    {
        assert_eq!(ended, alone);
    }
    assert!(server_directories(&fixture).len() > 1);
    assert!(fixture
        .root
        .join("compiler/util/build/classes/kotlin/test")
        .is_dir());

    let _ = std::fs::remove_dir_all(&fixture.root);
}
