typealias MyAlias<T> = List<T>
typealias ConstAlias<T> = List<String>

class Box<T>(val v: T)

fun <T> takeOut(x: Array<out T>): MyAlias<T> = x.toList()
fun <T> takeIn(x: MutableList<in T>, v: T): MyAlias<T> = listOf(v)
fun <T> takeNullable(x: T?): MyAlias<T> = if (x == null) emptyList() else listOf(x)
fun <T> takeNullableConst(x: T?): ConstAlias<T> = listOf("const")
fun <T> takeBoth(x: T?, y: T): MyAlias<T> = if (x == null) listOf(y) else listOf(x, y)
fun <T> takeBothConst(x: T?, y: T): ConstAlias<T> = listOf("both")
fun <T> takeOutBox(x: Array<out List<T>>): ConstAlias<T> = listOf("outBox")
fun <T> takeBoxedOut(x: MutableList<out Box<T>>): ConstAlias<T> = listOf("boxedOut")
fun <T> takeDnn(x: T & Any): ConstAlias<T> = listOf("dnn")
fun <T> takeDnnBoth(x: T & Any, y: T): ConstAlias<T> = listOf("dnnBoth")
fun <T> takeFn(f: () -> T): ConstAlias<T> = listOf("fn${f()}")
fun <T> takeNullableOut(x: Array<out T?>): ConstAlias<T> = listOf("nullableOut")
fun <T> takeListNullable(x: List<T>?): ConstAlias<T> = listOf("listNullable")

val s: String? = null
val outProp = takeOut(arrayOf("x"))
val inProp = takeIn(mutableListOf<Any>(), "x")
val nullLitProp = takeNullable("x")
val nullVarProp = takeNullable(s)
val bothProp = takeBoth(null, s)
val outBoxProp = takeOutBox(arrayOf(listOf(1)))
val boxedOutProp = takeBoxedOut(mutableListOf(Box(1)))
val dnnProp = takeDnn("x")
val fnProp = takeFn { 1 }
val nullableOutProp = takeNullableOut(arrayOf<String?>("x"))
val listNullableProp = takeListNullable(listOf(s))

fun box(): String {
    // Each result is read at the type the alias binds, so a wrong binding fails to compile or run.
    val out: List<String> = outProp
    val into: List<String> = inProp
    val nullLit: List<String> = nullLitProp
    val nullVar: List<String?> = nullVarProp
    val both: List<String?> = bothProp
    if (out != listOf("x")) return "out: $out"
    if (into != listOf("x")) return "in: $into"
    if (nullLit != listOf("x")) return "nullLit: $nullLit"
    if (nullVar != emptyList<String?>()) return "nullVar: $nullVar"
    if (both != listOf<String?>(null)) return "both: $both"
    if (outBoxProp != listOf("outBox")) return "outBox: $outBoxProp"
    if (boxedOutProp != listOf("boxedOut")) return "boxedOut: $boxedOutProp"
    if (dnnProp != listOf("dnn")) return "dnn: $dnnProp"
    if (fnProp != listOf("fn1")) return "fn: $fnProp"
    if (nullableOutProp != listOf("nullableOut")) return "nullableOut: $nullableOutProp"
    if (listNullableProp != listOf("listNullable")) return "listNullable: $listNullableProp"
    return "OK"
}
