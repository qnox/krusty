//! Differential bytecode checks for `Nothing`-typed `NotNullAssertion` expected-type adoption.

use super::common;

const COERCED_POSITIONS_AND_TARGETS: &str = r#"
@JvmInline
value class VI(val x: Int)

@JvmInline
value class VS(val s: String)

interface I {
    fun ping(): String
}

class IMPL : I {
    override fun ping(): String = "ok"
}

class DelegateBody : I by null!!

val sIn: String? = null

class Fields {
    var prop: String = "init"
    var backing: String = "a"
        set(v) {
            field = null!!
        }
    val propExpr: String get() = null!!
    val propExplicit: String = sIn ?: null!!
    val propInferred = sIn ?: null!!
}

fun retString(): String = null!!
fun retBlockString(): String { return null!! }
fun retSet(): Set<String> = null!!
fun retInt(): Int = null!!
fun retBool(): Boolean = null!!
fun retChar(): Char = null!!
fun retUInt(): UInt = null!!
fun retVI(): VI = null!!
fun retVS(): VS = null!!
fun <T : Any> retBoundedAny(): T = null!!
fun <T : Comparable<T>> retBoundedComparable(): T = null!!
fun <T> retDNN(): T & Any = null!!

fun fromVoidString(x: Nothing?): String = x!!
fun fromVoidInt(x: Nothing?): Int = x!!
fun fromVoidBool(x: Nothing?): Boolean = x!!
fun fromVoidVI(x: Nothing?): VI = x!!

fun localsAndAssigns(x: String?, n: Nothing?) {
    val s: String = null!!
    val eTyped: String = x ?: null!!
    val eNothing: String = n ?: null!!
    var m: String = "a"
    m = null!!
    m = x ?: null!!
    val inferred = x ?: null!!
    var cap: String = "c"
    val setter: () -> Unit = { cap = null!! }
    setter()
    val f: (String?) -> String = { it ?: null!! }
    f("a")
}

fun defaultAndCond(b: Boolean?, s: String = null!!): Int {
    if (null!!) return 1
    while (b ?: null!!) {
        return 2
    }
    return 3
}

fun singleElvis(x: String?): String = x ?: null!!
"#;

const NON_ADOPTED_AND_NON_COERCED: &str = r#"
fun sink(s: String) {}
fun sinkAny(a: Any) {}

fun retAny(): Any = null!!
fun retAnyNullable(): Any? = null!!
fun retStringNullable(): String? = null!!
fun retIntNullable(): Int? = null!!
fun <T> retUnbounded(): T = null!!
fun retUnit(): Unit = null!!
fun retNothing(): Nothing = null!!

fun inferredFun(x: String?) = x ?: null!!

fun nonCoercedPositions(b: Boolean, x: String, y: String?) {
    sink(null!!)
    sink(y ?: null!!)
    sinkAny(y ?: null!!)
    null!!
    y ?: null!!
    val s = y ?: null!!
    val ifBranch: String = if (b) x else null!!
    val nestedLeft: String = (y ?: null!!) ?: x
    val blockBranch: String = if (b) x else { null!! }
}

fun elvisAnyReturn(x: String?): Any = x ?: null!!
fun lambdaAny(x: String?): () -> Any = { x ?: null!! }
"#;

#[test]
fn bottom_not_null_expected_type_matches_kotlinc_bytecode() {
    let coerced =
        common::classes_against_kotlinc_module(&[("Coerced.kt", COERCED_POSITIONS_AND_TARGETS)]);
    assert_eq!(coerced.differences(), Vec::<String>::new());

    let non_coerced =
        common::classes_against_kotlinc_module(&[("NonCoerced.kt", NON_ADOPTED_AND_NON_COERCED)]);
    assert_eq!(non_coerced.differences(), Vec::<String>::new());
}
