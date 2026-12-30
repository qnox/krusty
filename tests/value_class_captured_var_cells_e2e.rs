//! The holder a captured value class `var` lives in.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassCapturedVarCells.kt");

#[test]
fn a_captured_value_class_var_lives_in_the_holder_kotlinc_gives_it() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassCapturedVarCells",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &[
            "ValueClassCapturedVarCellsKt",
            "ValueClassCapturedVarCellsKt$box$Next",
            "ValueClassCapturedVarCellsKt$box$r$1",
            "ValueClassCapturedVarCellsKt$box$Held",
            "ValueClassCapturedVarCellsKt$box$Fixed",
            "I",
            "S",
        ],
    );
}

/// PLATFORM-SPECIFIC: the holder class a superclass constructor takes, and the cast to it, are JVM
/// ABI. The program stays out of the shared set because Wasm does not yet pass a captured holder
/// through a superclass constructor.
#[test]
fn a_local_superclass_takes_the_holder_its_subclass_passes_on() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassInheritedCapturedVarCell",
        r#"
@JvmInline
value class I(val n: Int)

fun box(): String {
    var o: I = I(1)
    open class Base {
        open fun current(): Any = o
    }
    class Sub : Base() {
        override fun current(): Any {
            o = I(7)
            return super.current()
        }
    }
    return if ("${Sub().current()}" == "I(n=7)") "OK" else "fail"
}
"#,
        &[
            "ValueClassInheritedCapturedVarCellKt",
            "ValueClassInheritedCapturedVarCellKt$box$Base",
            "ValueClassInheritedCapturedVarCellKt$box$Sub",
            "I",
        ],
    );
}
