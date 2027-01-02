// WITH_STDLIB

// The `Double` and `Float` forms of `maxOf`/`minOfOrNull` are `@OverloadResolutionByLambdaReturnType`;
// a lambda that produces neither drops them before specificity is ranked, so the generic form is
// the one selected even where the receiver (`IntArray`, `CharSequence`) names no type parameter.
fun maxChar(text: CharSequence): Char = text.maxOf { it }

fun maxCode(text: CharSequence): Int = text.maxOf { it.code }

fun maxInt(values: IntArray): Int = values.maxOf { it }

fun minText(values: IntArray): String? = values.minOfOrNull { it.toString() }

fun maxAsDouble(values: IntArray): Double = values.maxOf { it.toDouble() }

fun box(): String {
    if (maxChar("abc") != 'c') return "char"
    if (maxCode("ab") != 98) return "code"
    if (maxInt(intArrayOf(3, 9, 4)) != 9) return "int"
    if (minText(intArrayOf(30, 9, 4)) != "30") return "text"
    if (minText(intArrayOf()) != null) return "empty"
    if (maxAsDouble(intArrayOf(3, 9)) != 9.0) return "double"
    return "OK"
}
