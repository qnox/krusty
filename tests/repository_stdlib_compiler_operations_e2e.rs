//! A build tool passes the stdlib under its repository name, with no Kotlin distribution beside it.
//! Its declarations are still the compiler's, so krusty applies the same operations to them.
use super::common;

const SOURCE: &str = include_str!("box_regressions/stdlibCompilerOperations.kt");

#[test]
fn a_repository_named_stdlib_compiles_like_kotlinc() {
    let directory = common::scratch_dir().expect("allocate repository directory");
    let stdlib = directory.join("kotlin-stdlib-2.5.0.jar");
    std::fs::copy(common::stdlib_jar(), &stdlib).expect("copy stdlib under its repository name");
    let classes =
        common::classes_against_kotlinc_module_on_stdlib(&[("Stdlib.kt", SOURCE)], &stdlib);
    assert_eq!(classes.differences(), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(directory);
}

/// A command line that names a stdlib and omits `-no-stdlib` has two copies on its classpath. The
/// first one is the compiler's stdlib, as for kotlinc.
#[test]
fn a_named_stdlib_ahead_of_the_default_one_compiles_like_kotlinc() {
    let directory = common::scratch_dir().expect("allocate repository directory");
    let stdlib = directory.join("kotlin-stdlib-2.5.0.jar");
    std::fs::copy(common::stdlib_jar(), &stdlib).expect("copy stdlib under its repository name");
    let classes = common::classes_against_kotlinc_module_cp(
        &[("Stdlib.kt", SOURCE)],
        std::slice::from_ref(&stdlib),
    );
    assert_eq!(classes.differences(), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn the_operations_run_like_kotlinc() {
    common::expect_box_same_as_kotlinc(SOURCE, "stdlib_compiler_operations");
}
