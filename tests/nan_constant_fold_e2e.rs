//! A floating operation whose result is NaN (`0.0 / 0`, `Infinity - Infinity`) is folded to the NaN
//! constant by kotlinc through 2.4 and left to run from 2.5 (`dconst_0; dconst_0; ddiv`). A
//! `const val` keeps its NaN, and so does a read of `Double.NaN`. The comparison runs against the
//! kotlinc release the environment selects, so each release has its own behavior pinned.
use super::common::{self, compare_with_kotlinc_plugin, method_instructions};

const SOURCE: &str = "const val INF = 1.0 / 0\n\
    const val NAN = 0.0 / 0.0\n\
    val zeroOverZero = 0.0 / 0.0\n\
    val infMinusInf = INF - INF\n\
    val floatNan = 0.0f / 0f\n\
    val remainder = 1.0 % 0.0\n\
    val negated = -(0.0 / 0.0)\n\
    val text = (0.0 / 0.0).toString()\n\
    val fromConst = NAN\n\
    val fromProperty = Double.NaN\n\
    val infinity = 1.0 / 0\n\
    val comparison = 0.0 / 0 == 0.0 / 0\n";

#[test]
fn a_nan_result_is_folded_like_the_selected_kotlinc_release() {
    let built = compare_with_kotlinc_plugin(
        "NanConstantFold",
        SOURCE,
        "NanConstantFoldKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are required");
    let member = "static {};";
    let reference = method_instructions(&built.reference, member);
    assert!(
        !reference.is_empty(),
        "kotlinc emits the static initializer"
    );
    assert_eq!(method_instructions(&built.krusty, member), reference);
}

#[test]
fn a_nan_operand_is_folded_like_the_selected_kotlinc_release() {
    let built = compare_with_kotlinc_plugin(
        "NanOperandFold",
        include_str!("box_regressions/nanOperandFold.kt"),
        "NanOperandFoldKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are required");
    for (result, member) in [
        ("int", "compare"),
        ("int", "convert"),
        ("boolean", "equal"),
        ("boolean", "boxed"),
        ("boolean", "less"),
        ("java.lang.String", "text"),
    ] {
        let signature = format!("public static final {result} {member}();");
        let reference = method_instructions(&built.reference, &signature);
        assert!(!reference.is_empty(), "kotlinc emits {member}");
        assert_eq!(
            method_instructions(&built.krusty, &signature),
            reference,
            "{member}"
        );
    }
}

const NEGATED_NAN: &str = "fun negatedDouble(): Double {\n\
    \x20   val nan = Double.NaN\n\
    \x20   val minus = -Double.NaN\n\
    \x20   return nan + minus\n\
    }\n\
    fun negatedFloat(): Float = -Float.NaN\n\
    fun box(): String = if (negatedDouble().isNaN() && negatedFloat().isNaN()) \"OK\" else \"fail\"\n";

/// A negated NaN constant in a body is a `dneg`/`fneg` from 2.5, and a folded constant before.
#[test]
fn a_negated_nan_is_folded_like_the_selected_kotlinc_release() {
    common::expect_box_ok_with_stdlib(NEGATED_NAN, "NegatedNan");
    let built = compare_with_kotlinc_plugin(
        "NegatedNan",
        NEGATED_NAN,
        "NegatedNanKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are required");
    for member in [
        "public static final double negatedDouble();",
        "public static final float negatedFloat();",
    ] {
        let reference = method_instructions(&built.reference, member);
        assert!(!reference.is_empty(), "kotlinc emits {member}");
        assert_eq!(
            method_instructions(&built.krusty, member),
            reference,
            "{member}"
        );
    }
}
