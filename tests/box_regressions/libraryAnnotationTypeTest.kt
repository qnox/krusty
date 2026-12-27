// WITH_STDLIB

// A value is tested against an annotation class of a library. No class of the program implements
// it, so the test is false for every value.
fun isDeprecation(value: Any): Boolean = value is Deprecated

fun box(): String {
    if (isDeprecation("text")) return "string"
    if (isDeprecation(Any())) return "any"
    return "OK"
}
