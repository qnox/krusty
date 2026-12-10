//! An explicit call of a builtin arithmetic operator (`a.plus(b)`) is the same constant as the
//! operator spelling (`a + b`): the checker evaluates it, so an annotation argument or a `const val`
//! read built from one is a compile-time constant, as in kotlinc.

use super::common;

const SOURCE: &str = r#"
annotation class Ann(val value: Int, val wide: Long, val real: Double)

const val SUM = 5.plus(3)
const val CHAIN = SUM

@Ann(5.plus(3), 7L.minus(3).times(2L).div(2L), 7.5.rem(2.0))
class Direct

@Ann(CHAIN, SUM.rem(3).toLong(), 1.0)
class ThroughConst

fun box(): String = if (CHAIN == 8) "OK" else "fail"
"#;

#[test]
fn explicit_arithmetic_calls_are_checker_constants() {
    assert_eq!(
        common::expect_box_run_with_stdlib(SOURCE, "ExplicitArithmetic"),
        "OK"
    );
    common::assert_classes_identical_to_kotlinc(
        "ExplicitArithmetic",
        SOURCE,
        &["Ann", "Direct", "ThroughConst", "ExplicitArithmeticKt"],
    );
}
