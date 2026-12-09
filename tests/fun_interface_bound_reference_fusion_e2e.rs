//! A bound function reference converted to a fun interface is one class.
//!
//! kotlinc fuses the reference with its conversion: the class implements the interface and
//! `FunctionAdapter`, stores the bound receiver as `$tmp0`, calls the target itself, and reflects a
//! `FunctionReferenceImpl` bound to that receiver as its delegate. No reference class and no
//! wrapper around it is written.

use super::common;

const SOURCE: &str = include_str!("box_regressions/funInterfaceBoundReferenceFusion.kt");

#[test]
fn a_bound_reference_converted_to_a_fun_interface_is_one_class() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceBoundReferenceFusion",
        SOURCE,
        &[
            "FunInterfaceBoundReferenceFusionKt",
            "FunInterfaceBoundReferenceFusionKt$box$n1$1",
            "FunInterfaceBoundReferenceFusionKt$box$1",
            "FunInterfaceBoundReferenceFusionKt$box$2",
            "FunInterfaceBoundReferenceFusionKt$box$a1$1",
            "FunInterfaceBoundReferenceFusionKt$box$3",
            "FunInterfaceBoundReferenceFusionKt$box$4",
            "FunInterfaceBoundReferenceFusionKt$box$5",
            "FunInterfaceBoundReferenceFusionKt$box$o1$1",
            "FunInterfaceBoundReferenceFusionKt$box$6",
            "O",
        ],
    );
}

/// PLATFORM-SPECIFIC: on the JVM a fused conversion of an unsigned bound receiver equals the same
/// reference stored in a variable and converted, because the delegate boxes the receiver as its
/// value class (`kotlin.UInt`), not as the `Integer` of its carrier. kotlinc-native answers
/// otherwise, so the program is not a shared box regression.
#[test]
fn a_fused_conversion_of_an_unsigned_receiver_equals_a_stored_reference() {
    common::expect_box_ok_with_stdlib(
        "fun interface Num {\n\
         \x20   fun num(): Int\n\
         }\n\
         fun num(f: Num): Num = f\n\
         fun box(): String {\n\
         \x20   val u = 7u\n\
         \x20   val fused = num(u::hashCode)\n\
         \x20   if (fused.num() != 7) return \"FAIL invoke ${fused.num()}\"\n\
         \x20   val stored = u::hashCode\n\
         \x20   val converted: Num = num(stored)\n\
         \x20   if (fused != converted) return \"FAIL fused differs from a stored reference\"\n\
         \x20   if (fused.hashCode() != converted.hashCode()) return \"FAIL hashes differ\"\n\
         \x20   return \"OK\"\n\
         }\n",
        "FusedUnsignedReceiver",
    );
}

/// A reference that binds one context argument is fused too; a release whose carrier shares one slot
/// between a lone context and the receiver hands it to the delegate as that receiver.
#[test]
fn a_reference_with_a_context_argument_is_one_class() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceContextReference",
        include_str!("box_regressions/funInterfaceContextReference.kt"),
        &[
            "FunInterfaceContextReferenceKt",
            "FunInterfaceContextReferenceKt$box$p1$1$1",
            "FunInterfaceContextReferenceKt$box$p2$1$1",
            "FunInterfaceContextReferenceKt$box$p3$1$1",
        ],
    );
}

/// PLATFORM-SPECIFIC: on the JVM fused conversions over different context arguments compare
/// unequal. kotlinc-wasm compares them equal (its own defect pins that), so the program is not a
/// shared box regression.
#[test]
fn fused_conversions_over_different_contexts_compare_unequal() {
    common::expect_box_ok_with_stdlib(
        "// LANGUAGE: +ContextParameters +CallableReferencesToContextual\n\
         fun interface Named {\n\
         \x20   fun name(): String\n\
         }\n\
         fun named(f: Named): Named = f\n\
         context(prefix: String)\n\
         fun prefixed(): String = prefix + \"!\"\n\
         fun box(): String {\n\
         \x20   val a: Named = context(\"A\") { named(::prefixed) }\n\
         \x20   val b: Named = context(\"B\") { named(::prefixed) }\n\
         \x20   return if (a == b) \"FAIL different contexts compare equal\" else \"OK\"\n\
         }\n",
        "FusedDifferentContexts",
    );
}
