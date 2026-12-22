//! Differential bytecode checks for compile-time constant folding of mixed numeric comparisons,
//! template `null`, `String.plus`, and signed `floorDiv`/`mod`.

use super::common;

const CONST_EVAL_SOURCE: &str = r#"
const val byteVal = 2.toByte()
const val shortVal = 2.toShort()
const val intVal = 2
const val longVal = 2L
const val floatVal = 2.0f
const val doubleVal = 2.0

const val mixedDoubleByteLt = doubleVal < byteVal
const val mixedFloatByteLt = floatVal < byteVal
const val mixedLongIntGt = longVal > 1
const val nanLt = Double.NaN < 1.0
const val nanGt = Double.NaN > 1.0
const val negZeroLt = -0.0 < 0.0
const val negZeroLe = -0.0 <= 0.0
const val mixedZero = -0.0f < 0.0

const val templateNull = "1 ${null}"
const val templateParenNull = "1 ${(null)}"

const val plusStr = "123".plus("other")
const val plusInt = "123".plus(1)
const val plusUInt = "123".plus(1u)

const val byteFloorDiv = (-1).toByte().floorDiv(2.toByte())
const val shortFloorDiv = (-1).toShort().floorDiv(2.toShort())
const val intFloorDiv = (-1).floorDiv(2)
const val longFloorDiv = (-1L).floorDiv(2L)

const val byteMod = (-1).toByte().mod(2.toByte())
const val shortMod = (-3).toShort().mod(2.toShort())
const val intMod = (-1).mod(2)
const val longMod = (-1L).mod(2L)
const val floatMod = (-1.0f).mod(2.0f)
const val doubleMod = (-1.0).mod(2.0)

fun readAll(): String =
    "$mixedDoubleByteLt|$mixedFloatByteLt|$mixedLongIntGt|$nanLt|$nanGt|$negZeroLt|$negZeroLe|$mixedZero|" +
        "$templateNull|$templateParenNull|$plusStr|$plusInt|$plusUInt|" +
        "$byteFloorDiv|$shortFloorDiv|$intFloorDiv|$longFloorDiv|" +
        "$byteMod|$shortMod|$intMod|$longMod|$floatMod|$doubleMod"
"#;

#[test]
fn const_eval_signed_and_string_builtins_match_kotlinc_bytecode() {
    let report =
        common::classes_against_kotlinc_module(&[("ConstEvalBuiltins.kt", CONST_EVAL_SOURCE)]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
