//! Differential bytecode and `@Metadata` checks for inferred typealias abbreviations across
//! variance projections, nullable/definitely-non-null wrappers, and function-typed parameters.

use super::common;

const ALIAS_ARGUMENT_BINDING_SOURCE: &str = r#"
typealias MyAlias<T> = List<T>
typealias ConstAlias<T> = List<String>

class Box<T>(val v: T)

fun <T> takeOut(x: Array<out T>): MyAlias<T> = emptyList()
fun <T> takeIn(x: MutableList<in T>, v: T): MyAlias<T> = emptyList()
fun <T> takeNullable(x: T?): MyAlias<T> = emptyList()
fun <T> takeNullableConst(x: T?): ConstAlias<T> = emptyList()
fun <T> takeBoth(x: T?, y: T): MyAlias<T> = emptyList()
fun <T> takeBothConst(x: T?, y: T): ConstAlias<T> = emptyList()
fun <T> takeOutBox(x: Array<out List<T>>): ConstAlias<T> = emptyList()
fun <T> takeBoxedOut(x: MutableList<out Box<T>>): ConstAlias<T> = emptyList()
fun <T> takeDnn(x: T & Any): ConstAlias<T> = emptyList()
fun <T> takeDnnBoth(x: T & Any, y: T): ConstAlias<T> = emptyList()
fun <T> takeFn(f: () -> T): ConstAlias<T> = emptyList()
fun <T> takeNullableOut(x: Array<out T?>): ConstAlias<T> = emptyList()
fun <T> takeListNullable(x: List<T>?): ConstAlias<T> = emptyList()

val s: String? = null
val alist = arrayListOf(1, 2, 3)
val outProp = takeOut(arrayOf("x"))
val inProp = takeIn(mutableListOf<Any>(), "x")
val nullLitProp = takeNullable("x")
val nullVarProp = takeNullable(s)
val nullConstLitProp = takeNullableConst("x")
val nullConstVarProp = takeNullableConst(s)
val bothProp = takeBoth(null, s)
val bothConstProp = takeBothConst(null, s)
val outBoxProp = takeOutBox(arrayOf(listOf(1)))
val boxedOutProp = takeBoxedOut(mutableListOf(Box(1)))
val dnnProp = takeDnn("x")
val dnnBothProp = takeDnnBoth("x", s)
val fnProp = takeFn { 1 }
val nullableOutProp = takeNullableOut(arrayOf<String?>("x"))
val listNullableProp = takeListNullable(listOf(s))

fun useAll(): Int =
    alist.size + outProp.size + inProp.size + nullLitProp.size + nullVarProp.size +
        nullConstLitProp.size + nullConstVarProp.size + bothProp.size + bothConstProp.size +
        outBoxProp.size + boxedOutProp.size + dnnProp.size + dnnBothProp.size + fnProp.size +
        nullableOutProp.size + listNullableProp.size
"#;

#[test]
fn result_alias_argument_binding_matches_kotlinc_bytecode() {
    let report = common::classes_against_kotlinc_module(&[(
        "ResultAliasArgumentBinding.kt",
        ALIAS_ARGUMENT_BINDING_SOURCE,
    )]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
