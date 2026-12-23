// WITH_STDLIB

// A lambda whose tail is a generic call result and whose function type declares a wider result
// narrows the erased result once, to the declared result: kotlinc casts the `Object` the call
// leaves straight to that type instead of to the call's own result type first.

val charSequenceOf: (List<String>) -> CharSequence = { it[0] }

val anyOf: (List<String>) -> Any = { it[0] }

val comparableOf: (List<String>) -> Comparable<String> = { values -> values.first() }

fun box(): String {
    val values = listOf("a", "b")
    if (charSequenceOf(values) != "a") return "FAIL charSequence"
    if (anyOf(values) != "a") return "FAIL any"
    if (comparableOf(values) != "a") return "FAIL comparable"
    val matched = Regex("[a-z]").replace("x1y") { match -> match.groupValues[0] }
    if (matched != "x1y") return "FAIL replace: $matched"
    return "OK"
}
