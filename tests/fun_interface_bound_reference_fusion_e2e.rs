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
            "FunInterfaceBoundReferenceFusionKt$box$fused$1",
            "FunInterfaceBoundReferenceFusionKt$box$stored$1",
            "FunInterfaceBoundReferenceFusionKt$box$fusedHash$1",
            "FunInterfaceBoundReferenceFusionKt$box$storedHash$1",
        ],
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

/// Context arguments and a receiver bound by one reference share the fused class: the receiver is
/// stored first, numbered after the contexts, and the delegate passes the contexts as an array.
#[test]
fn a_reference_with_contexts_and_a_receiver_is_one_class() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceReferenceContextsAndReceiver",
        include_str!("box_regressions/funInterfaceReferenceContextsAndReceiver.kt"),
        &[
            "FunInterfaceReferenceContextsAndReceiverKt",
            "FunInterfaceReferenceContextsAndReceiverKt$box$f1$1$1",
            "FunInterfaceReferenceContextsAndReceiverKt$box$f2$1$1",
            "FunInterfaceReferenceContextsAndReceiverKt$box$f3$1$1",
            "FunInterfaceReferenceContextsAndReceiverKt$box$a1$1$1",
            "FunInterfaceReferenceContextsAndReceiverKt$box$a2$1$1",
            "FunInterfaceReferenceContextsAndReceiverKt$box$a3$1$1",
        ],
    );
}

/// kotlinc calls and reflects an unsigned value class's `hashCode()` as its static `hashCode-impl`
/// over the carrier, for a direct call and a bound reference alike.
#[test]
fn an_unsigned_hash_code_is_the_value_class_static() {
    common::assert_classes_identical_to_kotlinc(
        "UnsignedHashCodeImpl",
        include_str!("box_regressions/unsignedHashCodeImpl.kt"),
        &[
            "UnsignedHashCodeImplKt",
            "UnsignedHashCodeImplKt$box$f$1",
            "UnsignedHashCodeImplKt$box$g$1",
        ],
    );
}

/// PLATFORM-SPECIFIC: the `hashCode-impl` static is the JVM's realization of a library value class's
/// `hashCode()`, one rule for every value class a class file declares so, not only the unsigned
/// ones. Kotlin/Native declines a boxed `kotlin.time.Duration` here, so the program is not a shared
/// box regression.
#[test]
fn a_library_value_class_hash_code_is_its_static() {
    common::assert_classes_identical_to_kotlinc(
        "LibraryValueClassHashCodeImpl",
        "import kotlin.time.Duration.Companion.seconds\n\
         fun box(): String {\n\
         \x20   val d = 3.seconds\n\
         \x20   val r = Result.success(1)\n\
         \x20   val h = d::hashCode\n\
         \x20   val i = r::hashCode\n\
         \x20   if (h() != d.hashCode() || i() != r.hashCode()) return \"FAIL\"\n\
         \x20   return \"OK\"\n\
         }\n",
        &[
            "LibraryValueClassHashCodeImplKt",
            "LibraryValueClassHashCodeImplKt$box$h$1",
            "LibraryValueClassHashCodeImplKt$box$i$1",
        ],
    );
}
