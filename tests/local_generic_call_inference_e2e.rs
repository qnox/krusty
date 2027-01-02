//! A call of a generic local function is inferred like any other call: the expected type, a cast
//! target and the arguments together solve its type parameters. A type variable that a builder
//! lambda's call still owns is that call's to solve, for local and top-level callees alike.

use super::common;

const PROGRAM: &str = include_str!("box_regressions/LocalGenericCallInference.kt");
const STEM: &str = "LocalGenericCallInference";

#[test]
fn a_local_generic_call_takes_its_type_arguments_from_the_expected_type() {
    assert_eq!(common::expect_box_run_with_stdlib(PROGRAM, STEM), "OK");
    common::assert_classes_identical_to_kotlinc(
        STEM,
        PROGRAM,
        &["LocalGenericCallInferenceKt", "Box", "Value", "Buildee"],
    );
}
