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
    let source = r#"const val folded = Double.NaN.toInt()
fun compare(): Int = 0.toByte().compareTo(Float.NaN)
fun convert(): Int = Double.NaN.toInt()
fun equal(): Boolean = Double.NaN == Double.NaN
fun boxed(): Boolean = Double.NaN.equals(Double.NaN)
fun less(): Boolean = Double.NaN < 0.0
fun text(): String = "n=" + Double.NaN
"#;
    let built = compare_with_kotlinc_plugin(
        "NanOperandFold",
        source,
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
