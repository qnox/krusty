//! A same-file extension call passes its receiver and arguments straight to the call, in source
//! order, as kotlinc does: no copy of either to a local first.

use super::common;

fn expect_method_matches(name: &str, src: &str, class: &str, method: &str) {
    match common::class_bytes_diff_against_kotlinc(name, &[], src, class, method) {
        None => panic!("reference kotlinc is provisioned"),
        Some(Ok(())) => {}
        Some(Err(difference)) => panic!("{difference}"),
    }
}

const SRC: &str = include_str!("box_regressions/extensionCallOperandsEvaluateOnceInSourceOrder.kt");

#[test]
fn an_extension_call_on_a_parameter_matches_kotlinc() {
    expect_method_matches(
        "ExtensionOperands",
        SRC,
        "ExtensionOperandsKt",
        "public static final java.lang.String fromParameter(",
    );
}

#[test]
fn an_extension_call_on_calls_matches_kotlinc() {
    expect_method_matches(
        "ExtensionOperands",
        SRC,
        "ExtensionOperandsKt",
        "public static final java.lang.String fromCalls(",
    );
}

#[test]
fn a_defaulted_extension_call_matches_kotlinc() {
    expect_method_matches(
        "ExtensionOperands",
        SRC,
        "ExtensionOperandsKt",
        "public static final java.lang.String withDefault(",
    );
}

#[test]
fn a_member_extension_call_matches_kotlinc() {
    expect_method_matches(
        "ExtensionOperands",
        SRC,
        "Scope",
        "public final java.lang.String go(",
    );
}

// A nullable-receiver extension called on a scalar value boxes the receiver where it is passed.
const NULLABLE_RECEIVER: &str =
    include_str!("box_regressions/aNullableReceiverExtensionOnAScalarRuns.kt");

#[test]
fn a_nullable_receiver_extension_on_a_scalar_matches_kotlinc() {
    expect_method_matches(
        "NullableReceiver",
        NULLABLE_RECEIVER,
        "NullableReceiverKt",
        "public static final int boxed(",
    );
}

// A call with a context parameter takes the context argument first and the extension receiver
// after it. The context argument is an implicit value, so kotlinc passes all three operands directly
// too, and each is still evaluated once, in source order.
const CONTEXT: &str =
    include_str!("box_regressions/contextExtensionCallOperandsEvaluateOnceInSourceOrder.kt");

#[test]
fn a_context_extension_call_matches_kotlinc() {
    expect_method_matches(
        "ContextOperands",
        CONTEXT,
        "ContextOperandsKt",
        "public static final java.lang.String inContext(",
    );
}

#[test]
fn a_context_supplied_by_a_receiver_matches_kotlinc() {
    expect_method_matches(
        "ContextOperands",
        CONTEXT,
        "ContextOperandsKt",
        "public static final java.lang.String drive(",
    );
}
