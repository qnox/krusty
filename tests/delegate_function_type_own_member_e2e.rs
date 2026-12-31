//! A function type delegated to a value of a class that declares `invoke` itself.

use super::common;

const SOURCE: &str = include_str!("box_regressions/delegatedFunctionTypeOwnMember.kt");

/// The forwarder calls the delegate at its own class, as kotlinc does (`E.invoke`), not through the
/// function interface it implements.
#[test]
fn a_delegated_function_type_calls_the_delegates_own_invoke() {
    common::assert_classes_identical_to_kotlinc(
        "delegate_function_type_own_member",
        SOURCE,
        &[
            "E",
            "Delegate_function_type_own_memberKt$doubling$1",
            "Wrapper",
        ],
    );
}
