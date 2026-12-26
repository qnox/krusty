//! A dependency's inline body that suspends, linked into a Native program.

use super::{run_native_abi_case, Outcome};

#[test]
fn native_library_body_calls_its_own_suspend_function() {
    let source =
        include_str!("../box_regressions/multimodule/DependencyBodyCallsItsOwnSuspendFunction.kt");
    crate::box_reference_classes::checked_box(source, "DependencyBodyCallsItsOwnSuspendFunction")
        .expect("pinned kotlinc must run the exact KLIB module graph");
    assert_eq!(
        run_native_abi_case(source, "DependencyBodyCallsItsOwnSuspendFunction"),
        Outcome::Pass,
        "a library body must call a suspend function its library declares"
    );
}

#[test]
fn native_dependency_inline_suspending_when_argument_at_erased_type_parameter() {
    let source = include_str!(
        "../box_regressions/multimodule/DependencyInlineSuspendingWhenArgumentAtErasedTypeParameter.kt"
    );
    crate::box_reference_classes::checked_box(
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
