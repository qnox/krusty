//! Differential bytecode-identity checks for boxed primitive bridge return and parameter casts
//! (`valueOf` followed by `checkcast` when the bridge target is a narrower reference type such as
//! `Number` or `Comparable`, omitted for `Object` and exact wrapper returns, and omitted after
//! value-class / unsigned `box-impl`).

use super::common;

fn assert_byte_identical_and_ok(stem: &str, source: &str, classes: &[&str]) {
    let classpath = [common::stdlib_jar()];
    for class in classes {
        match common::byte_diff_against_kotlinc_cp(stem, source, class, &classpath) {
            Some(Ok(())) => {}
            Some(Err(error)) => panic!("{stem}/{class}: {error}"),
            None => panic!("{stem}/{class}: reference kotlinc unavailable"),
        }
    }
    let output =
        common::compile_and_run_box(source, stem, &classpath, Some(&common::jdk_modules()))
            .unwrap_or_else(|| panic!("{stem}: box runner failed to compile/execute"));
    assert_eq!(output, "OK", "{stem}: unexpected box() output: {output:?}");
}

#[test]
fn boxed_primitive_return_bridges_cast_to_narrower_reference_targets_and_match_kotlinc() {
    // The shared program leaves the annotation optional for the targets that have none; the JVM
    // oracle needs it.
    let source = include_str!("box_regressions/BoxedPrimitiveBridgeReturnCast.kt")
        .replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let source = source.as_str();
    assert_byte_identical_and_ok(
        "BoxedPrimitiveBridgeReturnCast",
        source,
        &[
            "ChildNum",
            "ChildComp",
            "ChildAny",
            "ChildNullInt",
            "ChildLongNum",
            "ChildBoolComp",
            "ChildCharComp",
            "ChildValTag",
            "ChildValComp",
            "ChildUComp",
            "BoxedPrimitiveBridgeReturnCastKt",
        ],
    );
}

#[test]
fn boxed_primitive_parameter_bridges_cast_to_narrower_reference_targets_and_match_kotlinc() {
    let source = include_str!("box_regressions/BoxedPrimitiveBridgeParamCast.kt");
    assert_byte_identical_and_ok(
        "BoxedPrimitiveBridgeParamCast",
        source,
        &[
            "ChildParamNum",
            "ChildParamComp",
            "ChildParamAny",
            "BoxedPrimitiveBridgeParamCastKt",
        ],
    );
}

// PLATFORM-SPECIFIC: `java.io.Serializable` exists only on the JVM, so this bridge-return target
// is not part of the shared portable program above.
#[test]
fn boxed_primitive_return_bridge_casts_to_java_serializable_and_matches_kotlinc() {
    let source = r#"
interface ISer { fun foo(): java.io.Serializable }
open class BaseInt { open fun foo(): Int = 42 }
class ChildSer : BaseInt(), ISer

fun box(): String {
    val s: ISer = ChildSer()
    return if (s.foo() == 42) "OK" else "FAIL"
}
"#;
    assert_byte_identical_and_ok(
        "BoxedPrimitiveBridgeSerializableReturnCast",
        source,
        &["ChildSer", "BoxedPrimitiveBridgeSerializableReturnCastKt"],
    );
}
