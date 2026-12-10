//! A fixed-arity overload beats its vararg twin for a lone trailing lambda, also where the call's
//! declaration has an inferred result, as kotlinc selects.
use super::common;

#[test]
fn a_fixed_arity_overload_beats_its_vararg_twin_for_a_trailing_lambda_in_an_inferred_result() {
    let source = include_str!("box_regressions/varargTwinWithTrailingLambdaInInferredResult.kt");
    common::expect_box_ok_with_stdlib(source, "VarargTwinWithTrailingLambdaInInferredResult");
}

#[test]
fn a_default_between_a_vararg_and_the_trailing_lambda_leaves_the_elements_in_the_vararg() {
    let source =
        include_str!("box_regressions/varargWithDefaultBeforeTrailingLambdaInInferredResult.kt");
    common::expect_box_ok_with_stdlib(
        source,
        "VarargWithDefaultBeforeTrailingLambdaInInferredResult",
    );
}

#[test]
fn a_strictly_more_specific_vararg_overload_beats_the_fixed_arity_one_in_an_inferred_result() {
    let source = include_str!("box_regressions/varargMoreSpecificThanFixedInInferredResult.kt");
    common::expect_box_ok_with_stdlib(source, "VarargMoreSpecificThanFixedInInferredResult");
}

#[test]
fn a_strictly_more_specific_dependency_vararg_overload_beats_the_fixed_arity_one() {
    let program =
        include_str!("box_regressions/multimodule/varargMoreSpecificThanFixedFromDependency.kt");
    let (library, main) = program
        .split_once("// MODULE: main(lib)\n")
        .expect("the fixture declares a main module");
    let library = library
        .strip_prefix("// MODULE: lib\n")
        .expect("the fixture starts with its library module");
    let library = common::compile_libs("VarargMoreSpecificFromDependency", &[("Lib.kt", library)])
        .expect("krusty builds the library");
    let runtime = [library, common::stdlib_jar()];
    assert_eq!(
        common::expect_box_run(
            main,
            "Main",
            &runtime,
            Some(common::jdk_modules().as_path())
        ),
        "OK"
    );
}
