// An `@InlineOnly` call's argument that is a type operation stays where the inlined body loads it:
// a cast, an `is`/`!is` check and an `as?` store no local and jump only within the argument, so
// kotlinc keeps the receiver on the operand stack instead of storing it to a temporary. A non-null
// cast of a value other than a stable local, and an `as?` of one, check it through a temporary,
// so kotlinc stores those arguments.

val sb = StringBuilder()

fun word(): Any = "w"

fun template(range: ClosedFloatingPointRange<Float>) { sb.appendLine("${range as Any}") }
fun castNonNull(value: Any) { sb.appendLine(value as CharSequence) }
fun castNullable(value: Any?) { sb.appendLine(value as Any) }
fun castToNullable(value: Any?) { sb.appendLine(value as CharSequence?) }
fun castResult() { sb.appendLine(word() as String) }
fun isResult() { sb.appendLine(word() is CharSequence) }
fun safeCastResult() { sb.appendLine(word() as? CharSequence) }
fun isCheck(value: Any) { sb.appendLine(value is CharSequence) }
fun notIsCheck(value: Any) { sb.appendLine(value !is CharSequence) }
fun nullableIsCheck(value: Any?) { sb.appendLine(value is CharSequence?) }
fun safeCast(value: Any) { sb.appendLine(value as? CharSequence) }
fun mutableListCast(value: Any) { sb.appendLine(value as MutableList<*>) }
fun mutableListCheck(value: Any) { sb.appendLine(value is MutableList<*>) }
fun mutableListSafeCast(value: Any) { sb.appendLine(value as? MutableList<*>) }

fun box(): String {
    template(1.5f..2.5f)
    castNonNull("a")
    castNullable("b")
    castToNullable(null)
    castResult()
    isResult()
    safeCastResult()
    isCheck("c")
    notIsCheck(1)
    nullableIsCheck(null)
    safeCast(2)
    mutableListCast(mutableListOf(3))
    mutableListCheck("e")
    mutableListSafeCast("d")
    val seen = sb.toString()
    return if (seen == "1.5..2.5\na\nb\nnull\nw\ntrue\nw\ntrue\ntrue\ntrue\nnull\n[3]\nfalse\nnull\n") "OK" else seen
}
