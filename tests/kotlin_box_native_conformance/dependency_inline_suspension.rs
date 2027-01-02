//! A suspending `if` handed to a generic call inside an expanded library inline member of a
//! generic class.

use super::{run_native_abi_case, Outcome};

#[test]
fn native_dependency_inline_suspending_when_argument_at_erased_type_parameter() {
    let source = include_str!(
        "../box_regressions/multimodule/DependencyInlineSuspendingWhenArgumentAtErasedTypeParameter.kt"
    );
    super::super::box_reference_classes::checked_box(
        source,
        "DependencyInlineSuspendingWhenArgumentAtErasedTypeParameter",
    )
    .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(
            source,
            "DependencyInlineSuspendingWhenArgumentAtErasedTypeParameter"
        ),
        Outcome::Pass,
        "a suspending `if` handed to a generic call in an expanded inline member must keep its value at the erased parameter's bound"
    );
}
