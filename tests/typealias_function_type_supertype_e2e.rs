use super::common;

/// A class whose supertype is a typealias to a function type implements that function type: its
/// `invoke` overrides the function classifier's, with the arguments the alias expands to.
#[test]
fn a_class_implements_a_function_type_through_a_typealias() {
    let source = include_str!("box_regressions/typealiasFunctionTypeSupertype.kt");
    common::expect_box_same_as_kotlinc(source, "typealias_function_type_supertype");
}
