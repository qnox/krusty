//! Erased operand representation, KProperty invoke dispatch, ObjectRef shared-cell casts,
//! inlined let callable references on value classes, and suspend boxed value-class results.

use super::common;

const ERASED_INVOKE_BOX_FORWARDING: &str =
    include_str!("box_regressions/erasedInvokeBoxForwarding.kt");
const KPROPERTY_INVOKE_DISPATCH: &str = include_str!("box_regressions/kpropertyInvokeDispatch.kt");
const INLINED_LET_CALLABLE_REF_VALUE_CLASS: &str =
    include_str!("box_regressions/inlinedLetCallableRefValueClass.kt");
const OBJECT_REF_SHARED_CELL_CASTS: &str =
    include_str!("box_regressions/objectRefSharedCellCasts.kt");
const SUSPEND_BOXED_VALUE_CLASS_ERASED_SLOT: &str =
    include_str!("box_regressions/suspendBoxedValueClassErasedSlot.kt");

fn assert_byte_identical_and_runs_ok(file_name: &str, stem: &str, portable_source: &str) {
    let source = common::portable_sources::for_jvm(portable_source);
    let classes = common::classes_against_kotlinc_module(&[(file_name, &source)]);
    assert_eq!(
        classes.differences(),
        Vec::<String>::new(),
        "{file_name}: bytecode mismatch vs kotlinc"
    );
    common::expect_box_same_as_kotlinc(&source, stem);
}

#[test]
fn erased_invoke_box_forwarding_matches_kotlinc_and_runs() {
    assert_byte_identical_and_runs_ok(
        "ErasedInvokeBoxForwarding.kt",
        "ErasedInvokeBoxForwarding",
        ERASED_INVOKE_BOX_FORWARDING,
    );
}

#[test]
fn kproperty_and_kmutable_property_invoke_dispatch_matches_kotlinc_and_runs() {
    assert_byte_identical_and_runs_ok(
        "KpropertyInvokeDispatch.kt",
        "KpropertyInvokeDispatch",
        KPROPERTY_INVOKE_DISPATCH,
    );
}

#[test]
fn inlined_let_callable_reference_value_class_matches_kotlinc_and_runs() {
    assert_byte_identical_and_runs_ok(
        "InlinedLetCallableRefValueClass.kt",
        "InlinedLetCallableRefValueClass",
        INLINED_LET_CALLABLE_REF_VALUE_CLASS,
    );
}

#[test]
fn object_ref_shared_cell_casts_match_kotlinc_and_runs() {
    assert_byte_identical_and_runs_ok(
        "ObjectRefSharedCellCasts.kt",
        "ObjectRefSharedCellCasts",
        OBJECT_REF_SHARED_CELL_CASTS,
    );
}

#[test]
fn suspend_boxed_value_class_erased_slot_matches_kotlinc_and_runs() {
    assert_byte_identical_and_runs_ok(
        "SuspendBoxedValueClassErasedSlot.kt",
        "SuspendBoxedValueClassErasedSlot",
        SUSPEND_BOXED_VALUE_CLASS_ERASED_SLOT,
    );
}
