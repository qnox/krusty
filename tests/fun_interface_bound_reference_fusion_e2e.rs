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
    let source =
        krusty::conformance::prepare_test_source(SOURCE, krusty::conformance::TestTarget::Jvm);
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceBoundReferenceFusion",
        &source,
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
            "Z",
            "S",
            "FunInterfaceBoundReferenceFusionKt$box$fused$1",
            "FunInterfaceBoundReferenceFusionKt$box$stored$1",
            "FunInterfaceBoundReferenceFusionKt$box$fusedHash$1",
            "FunInterfaceBoundReferenceFusionKt$box$storedHash$1",
            "FunInterfaceBoundReferenceFusionKt$box$fusedZ$1",
            "FunInterfaceBoundReferenceFusionKt$box$storedZ$1",
            "FunInterfaceBoundReferenceFusionKt$box$7",
            "FunInterfaceBoundReferenceFusionKt$box$fusedS$1",
            "FunInterfaceBoundReferenceFusionKt$box$storedS$1",
            "FunInterfaceBoundReferenceFusionKt$box$fusedSNull$1",
            "FunInterfaceBoundReferenceFusionKt$box$storedSNull$1",
            "FunInterfaceBoundReferenceFusionKt$box$fusedR$1",
            "FunInterfaceBoundReferenceFusionKt$box$storedR$1",
        ],
    );
}

/// A reference that binds one context argument is fused too; a release whose carrier shares one slot
/// between a lone context and the receiver hands it to the delegate as that receiver.
#[test]
fn a_reference_with_a_context_argument_is_one_class() {
    let source = krusty::conformance::prepare_test_source(
        include_str!("box_regressions/funInterfaceContextReference.kt"),
        krusty::conformance::TestTarget::Jvm,
    );
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceContextReference",
        &source,
        &[
            "FunInterfaceContextReferenceKt",
            "Tag",
            "FunInterfaceContextReferenceKt$box$p1$1$1",
            "FunInterfaceContextReferenceKt$box$p2$1$1",
            "FunInterfaceContextReferenceKt$box$p3$1$1",
            "FunInterfaceContextReferenceKt$box$t1$1$1",
            "FunInterfaceContextReferenceKt$box$t2$1$1",
            "FunInterfaceContextReferenceKt$box$t3$1$1",
        ],
    );
}

/// kotlinc calls and reflects a library value class's `hashCode()` as its static `hashCode-impl`
/// over the carrier, for a direct call and a bound reference alike (`UInt`, `ULong`, `Result`).
#[test]
fn a_value_class_hash_code_is_its_static() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassHashCodeImpl",
        include_str!("box_regressions/valueClassHashCodeImpl.kt"),
        &[
            "ValueClassHashCodeImplKt",
            "ValueClassHashCodeImplKt$box$f$1",
            "ValueClassHashCodeImplKt$box$g$1",
            "ValueClassHashCodeImplKt$box$i$1",
        ],
    );
}

/// PLATFORM-SPECIFIC: compares the generated JVM bytecode for `kotlin.time.Duration::hashCode`
/// against kotlinc's static `hashCode-impl` lowering; shared runtime checks for non-unsigned
/// library value classes live in `tests/box_regressions/valueClassHashCodeImpl.kt`.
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

/// PLATFORM-SPECIFIC: kotlinc-native fails fused-vs-stored equality for a contextual value-class
/// reference; pin JVM bytecode and runtime equality against kotlinc.
#[test]
fn a_value_class_context_reference_matches_stored_delegate() {
    let source = "\
        // LANGUAGE: +ContextParameters +CallableReferencesToContextual\n\
        fun interface Named { fun name(): String }\n\
        fun named(f: Named): Named = f\n\
        @JvmInline value class Tag(val id: Int)\n\
        context(tag: Tag) fun tagged(): String = \"T${tag.id}\"\n\
        fun box(): String {\n\
        \x20   val t1: Named = context(Tag(1)) { named(::tagged) }\n\
        \x20   val t2: Named = context(Tag(1)) { val stored = ::tagged; named(stored) }\n\
        \x20   if (t1 != t2) return \"FAIL fused value context differs from stored\"\n\
        \x20   if (t1.hashCode() != t2.hashCode()) return \"FAIL fused value context hashes differ\"\n\
        \x20   return \"OK\"\n\
        }\n";
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceValueClassContextStoredDelegate",
        source,
        &[
            "FunInterfaceValueClassContextStoredDelegateKt",
            "Tag",
            "FunInterfaceValueClassContextStoredDelegateKt$box$t1$1$1",
            "FunInterfaceValueClassContextStoredDelegateKt$box$t2$1$stored$1",
        ],
    );
    let output = common::compile_and_run_box(
        source,
        "FunInterfaceValueClassContextStoredDelegate",
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
    );
    assert_eq!(output.as_deref(), Some("OK"));
}

/// Context arguments and a receiver bound by one reference share the fused class: the receiver is
/// stored first, numbered after the contexts, and the delegate passes the contexts as an array.
///
/// PLATFORM-SPECIFIC: kotlinc 2.4.21 crashes lowering a reference that binds a receiver and a context
/// (`JvmContextualReferenceBindingSeveralValuesCrashes`), so there is no 2.4.21 oracle for the
/// program and it cannot be a shared box regression; the comparison runs on the default release.
#[test]
fn a_reference_with_contexts_and_a_receiver_is_one_class() {
    common::assert_classes_identical_to_kotlinc(
        "FunInterfaceReferenceContextsAndReceiver",
        include_str!("fun_interface_fixtures/referenceContextsAndReceiver.kt"),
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
