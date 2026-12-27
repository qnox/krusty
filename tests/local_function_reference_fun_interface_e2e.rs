//! A local function reference converted to a Kotlin fun interface is one class that implements the
//! interface and `FunctionAdapter` and calls the function itself, like a reference to a top-level
//! function, instead of a reference carrier wrapped in a second class.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/localFunctionReferenceFusedWithFunInterface.kt");

#[test]
fn a_fused_local_function_reference_is_the_reference_compilers_class() {
    let classes = common::classes_against_kotlinc_module(&[("LocalFused.kt", PROGRAM)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "{:?}\n{:?}\n{}",
        classes.reference.keys().collect::<Vec<_>>(),
        classes.krusty.keys().collect::<Vec<_>>(),
        differences.join("\n\n")
    );
}

#[test]
fn a_fused_local_function_reference_runs() {
    common::expect_box_ok_with_stdlib(PROGRAM, "LocalFusedKt");
}
