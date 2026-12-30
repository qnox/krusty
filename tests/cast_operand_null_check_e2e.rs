//! kotlinc's `TypeOperatorLowering` checks every written non-null cast for null unless the operand
//! is a construction, a class object, a `!!`, or a `val` holding one. A primitive operand is boxed
//! and checked like any other, and so is the success branch of `as?` on an inline-class operand.

use super::common;

const SOURCE: &str = r#"
class Box(val s: String)

fun <T> run1(x: T, f: (T) -> Any?): Any? = f(x)

fun primitiveToInt(): Any? = run1(1) { it as Int }
fun primitiveToByte(): Any? = run1(1) { it as Byte }
fun primitiveToAny(): Any? = run1(1) { it as Any }
fun parameter(x: String): Any = x as CharSequence
fun primitiveParameter(x: Int): Any = x as Number
fun uint(x: UInt): Any? = x as? Int
fun constant(): Any = "a" as CharSequence
fun localVal(): Any {
    val b = Box("a")
    return b as Any
}
fun localConstant(): Any {
    val s = "a"
    return s as CharSequence
}
fun localVar(): Any {
    var b = Box("a")
    return b as Any
}
fun member(b: Box): Any = b.s as CharSequence
fun asserted(s: String?): Any = s!! as CharSequence
fun smart(x: Any): Any? {
    if (x is Double) {
        return x as Comparable<Double>
    }
    return null
}
fun <T : Any> generic(x: T): Any = x as Any

fun literal(): Any = 1 as Any
fun localScalarConstant(): Any {
    val s = 1
    return s as Any
}
fun assertedScalar(x: Int?): Any = x!! as Any
fun assertedScalarLocal(x: Int?): Any {
    val s = x!!
    return s as Any
}
fun localScalarVar(): Any {
    var s = 1
    return s as Any
}
fun arithmetic(x: Int): Any = (x + 1) as Any
suspend inline fun suspendArithmetic(x: Int): Any = (x + 1) as Any
suspend inline fun suspendWide(x: Long): Any = (x + 1L) as Any
fun nullableTarget(x: Int): Any? = x as Int?
fun scalarSame(x: Int): Int = x as Int
fun longSame(x: Long): Long = (x + 1L) as Long
fun <T : Int> bounded(x: T): Any = x as Number

@JvmInline value class Z(val v: Int)
fun <T : Z> boundedSafe(x: T): Int? = x as? Int
fun valueSafe(x: Z): Any? = x as? Int
fun valueWiden(x: Z): Any = x as Any

interface Named
@JvmInline value class N(val v: Int) : Named
fun <T> secondBound(x: T): Int? where T : Named, T : N = x as? Int
"#;

#[test]
fn non_null_casts_check_their_operand_like_kotlinc() {
    common::byte_diff_against_kotlinc_cp(
        "CastOperandNullCheck",
        SOURCE,
        "CastOperandNullCheckKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("CastOperandNullCheckKt differs from kotlinc: {diff}"));
}
