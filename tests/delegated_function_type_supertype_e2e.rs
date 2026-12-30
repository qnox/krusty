//! A class delegating a function type (`class C(f: (Int) -> Int) : (Int) -> Int by f`).

use super::common;

/// The delegation implements the function classifier's `invoke` for a function type with
/// parameters, a suspend one, a value class or `UInt` in it, two delegated function types, an
/// `invoke` the class also overrides, and a local class or object expression that delegates one.
#[test]
fn a_class_delegates_a_function_type() {
    let source = include_str!("box_regressions/delegatedFunctionTypeSupertype.kt");
    common::expect_box_same_as_kotlinc(source, "delegated_function_type_supertype");
}
