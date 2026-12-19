//! A suspend lambda whose parameter or receiver is a value class, as kotlinc writes its class.
//!
//! A suspend lambda is always a `SuspendLambda` class, never an `invokedynamic`, so nothing hands it
//! a value class through a generic slot except its own erased `FunctionN.invoke`. kotlinc therefore
//! lowers its body over each value class's carrier, as it lowers any function's: the typed `invoke`
//! takes the carrier and is mangled like a function taking a value class (`invoke-<hash>`, the
//! continuation hashed as `_`, its `Any?` result never), the erased bridge and `create` unbox the box
//! they receive (null-safely for a nullable reference carrier), the typed `invoke` boxes the carrier
//! again to hand it to `create`, and the parameter's spill field holds the carrier.
//!
//! krusty lowered the body over the box, as it does for a lambda an `invokedynamic` creates, and
//! named the typed `invoke` plainly, so its bridge called an `invoke` that did not exist.

use super::common;

/// Each listed class is written byte for byte as kotlinc writes it.
fn assert_classes_match_kotlinc(file: &str, source: &str, classes: &[&str]) {
    let built = common::classes_against_kotlinc_module(&[(file, source)]);
    let mismatches = classes
        .iter()
        .filter_map(|&class| {
            let reference = built
                .reference
                .get(class)
                .unwrap_or_else(|| panic!("kotlinc writes {class}"));
            let ours = built
                .krusty
                .get(class)
                .unwrap_or_else(|| panic!("krusty writes {class}"));
            (reference != ours).then(|| common::exact_class_difference(class, reference, ours))
        })
        .collect::<Vec<_>>();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n\n"));
}

const PARAMETERS: &str =
    include_str!("box_regressions/aValueClassParameterRunsThroughTheErasedBridgeAndCreate.kt");

// `generic` runs below but is left out of the byte comparison: its body reads `it.t` off the
// `Object` carrier with a `checkcast String`, where kotlinc appends the `Object` itself, a
// difference of the generic value-class property read in any body, not of the lambda class.
#[test]
fn a_value_class_parameter_takes_its_carrier_through_a_mangled_typed_invoke() {
    assert_classes_match_kotlinc(
        "SuspendValueParameters.kt",
        &common::portable_sources::for_jvm(PARAMETERS),
        &[
            "SuspendValueParametersKt$box$two$1",
            "SuspendValueParametersKt$box$receiver$1",
            "SuspendValueParametersKt$box$nullableReference$1",
            "SuspendValueParametersKt$box$nullableScalar$1",
            "SuspendValueParametersKt$box$unused$1",
            "SuspendValueParametersKt$box$nullableUnsigned$1",
        ],
    );
}

/// A lambda whose parameter type is inferred from a generic suspend function type, `T := IC`.
const INFERRED: &str = "import kotlin.coroutines.*\n\
@JvmInline value class IC(val s: String)\n\
fun builder(c: suspend () -> Unit) {\n\
\x20   c.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })\n\
}\n\
suspend fun <T> List<T>.onEach(c: suspend (T) -> Unit) {\n\
\x20   for (e in this) c(e)\n\
}\n\
fun box(): String {\n\
\x20   var res = \"\"\n\
\x20   builder { listOf(IC(\"O\"), IC(\"K\")).onEach { res += it.s } }\n\
\x20   return res\n\
}\n";

#[test]
fn an_inferred_value_class_parameter_is_mangled_like_a_declared_one() {
    assert_classes_match_kotlinc(
        "SuspendInferred.kt",
        INFERRED,
        &["SuspendInferredKt$box$1$1"],
    );
    common::expect_box_ok_with_stdlib(INFERRED, "SuspendInferred");
}
