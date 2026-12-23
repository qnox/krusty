//! Constant-expression temporaries created while lowering compound accesses, `++`/`--`, or
//! safe-index operands fold back into their uses when their lowered initializer evaluates to a
//! constant, matching kotlinc's `ConstEvaluationLowering` + `JvmOptimizationLowering` pipeline.

use super::common;

const SOURCE: &str = "\
import kotlin.reflect.KProperty

const val C = 2
var storage = 0

var Int.extProp: Int
    get() = storage + this
    set(v) {
        storage = v + this
    }

operator fun Array<String>.get(i1: Int, i2: Int) = this[0]
operator fun Array<String>.set(i1: Int, i2: Int, v: String) {
    this[0] = v
}
operator fun Array<String>.get(i1: Long) = this[0]
operator fun Array<String>.set(i1: Long, v: String) {
    this[0] = v
}
operator fun Array<String>.get(i1: Double) = this[0]
operator fun Array<String>.set(i1: Double, v: String) {
    this[0] = v
}
operator fun Array<String>.get(i1: Boolean) = this[0]
operator fun Array<String>.set(i1: Boolean, v: String) {
    this[0] = v
}
operator fun Array<String>.get(i1: String) = this[0]
operator fun Array<String>.set(i1: String, v: String) {
    this[0] = v
}
operator fun Array<String>.get(i1: Any?) = this[0]
operator fun Array<String>.set(i1: Any?, v: String) {
    this[0] = v
}
operator fun Array<String>.get(i1: UInt) = this[0]
operator fun Array<String>.set(i1: UInt, v: String) {
    this[0] = v
}

class BoxAny {
    operator fun get(k: Any) = \"\"
    operator fun set(k: Any, v: String) {}
}

class BoxNullable {
    operator fun get(k: Int?) = \"\"
    operator fun set(k: Int?, v: String) {}
}

class SafeIndexBox(var v: Int) {
    operator fun get(i: Int): Int = v + i
    operator fun set(i: Int, value: Int) {
        v = value
    }
}

class SafeIndexHolder(val box: SafeIndexBox)

operator fun String.getValue(thisRef: Any?, prop: KProperty<*>): String = this

fun foo(): Array<String> = arrayOf(\"\")
fun bar(): Int = 0

fun fNeg(s: Array<String>) { s[2, -2] += \"K\" }
fun fPos(s: Array<String>) { s[+2, 1 + 1] += \"K\" }
fun fConstVal(s: Array<String>) { s[C, -C] += \"K\" }
fun fToInt(s: Array<String>) { s[(-2L).toInt(), 2] += \"K\" }
fun fStrConcat(s: Array<String>) { s[\"a\" + \"b\"] += \"K\" }
fun fBoolNot(s: Array<String>) { s[!false] += \"K\" }
fun fLong(s: Array<String>) { s[-2L] += \"K\" }
fun fDouble(s: Array<String>) { s[-2.0] += \"K\" }
fun fNull(s: Array<String>) { s[null] += \"K\" }
fun fUInt(s: Array<String>) { s[1u + 1u] += \"K\" }
fun fInf(s: Array<String>) { s[1.0 / 0.0] += \"K\" }
fun fNan(s: Array<String>) { s[0.0 / 0.0] += \"K\" }
fun fBoxAny(b: BoxAny) { b[-2] += \"K\" }
fun fBoxNullable(b: BoxNullable) { b[-2] += \"K\" }
fun fInc(a: IntArray) { a[-1]++ }
fun fIncBin(a: IntArray) { a[1 + 1]++ }
fun fExtMemberNeg() { (-2).extProp += 1 }
fun fExtMemberInc() { (-2).extProp++ }
fun fSideEffects() { foo()[-2, bar()] += \"K\" }
fun fCastAny(b: BoxAny) { b[(-2) as Any] += \"K\" }
fun fCastInt(s: Array<String>) { s[(-2) as Int, 1 + 1] += \"K\" }

fun fMultilineInc(a: IntArray) {
    a[
        1 + 1
    ]++
}

fun fMultilineNegInc(a: IntArray) {
    a[
        -2
    ]++
}

fun fDelegateConst(): String {
    val d by \"hello\"
    return d
}

fun fSafeIndex(holder: SafeIndexHolder?) {
    holder?.box[-1]++
}
";

#[test]
fn constant_temporary_folding_is_byte_identical_to_kotlinc() {
    for class in [
        "ConstantTemporaryFoldingKt",
        "BoxAny",
        "BoxNullable",
        "SafeIndexBox",
        "SafeIndexHolder",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "ConstantTemporaryFolding",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc: {diff}"));
    }
}
