use super::common;

// A lambda in a local class's initializer reads a captured receiver through the constructor
// parameter; the box suite compares this program's classes byte for byte.
#[test]
fn an_initializer_lambda_of_a_local_class_reads_a_captured_receiver() {
    common::expect_box_ok_with_stdlib(
        include_str!("box_regressions/LocalClassInitializerLambdaReceivers.kt"),
        "LocalClassInitializerLambdaReceivers",
    );
}
