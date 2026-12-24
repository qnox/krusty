use super::common;

/// A lambda argument that writes every parameter type carries its function shape, so it is
/// evidence for a constructor's type variables as it is for a function call's: the variables the
/// lambdas and producers constrain are inferred as kotlinc infers them, not completed from `Any?`.
#[test]
fn an_explicitly_typed_lambda_is_evidence_for_constructor_type_variables() {
    let source = include_str!("box_regressions/constructorExplicitLambdaEvidence.kt");
    common::expect_box_same_as_kotlinc(source, "constructor_explicit_lambda_evidence");
}
