//! A function reference invoked where it is written is the call it adapts.
//!
//! kotlinc expands `(::f)(x)` as it expands an immediately invoked lambda: no reference class, no
//! `Function` object, and the operands are the call's own arguments. Receiver-bound, unbound,
//! constructor and defaulted references take the same expansion, so `box` holds only the calls. A
//! property reference is a `KProperty` object and keeps its class.

use super::common;

const SOURCE: &str = include_str!("box_regressions/inPlaceReferenceInvocation.kt");

#[test]
fn a_function_reference_invoked_in_place_is_its_call() {
    common::assert_classes_identical_to_kotlinc(
        "InPlaceReference",
        SOURCE,
        &["InPlaceReferenceKt"],
    );
}
