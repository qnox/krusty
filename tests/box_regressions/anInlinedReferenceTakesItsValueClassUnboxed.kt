// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS
// LANGUAGE: +InlineClasses

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val value: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int) {
    fun next(): Int = value + 1
}

fun shout(id: Id): String = id.value + "!"

inline fun <T, R> call(x: T, f: (T) -> R): R = f(x)

fun box(): String {
    val ids = listOf(Id("O"), Id("K"))
    val values = ids.map(Id::value).joinToString("")
    if (values != "OK") return "property: $values"
    val shouted = ids.map(::shout).joinToString("")
    if (shouted != "O!K!") return "function: $shouted"
    val wrapped = listOf("a").map(::Id).joinToString("") { it.value }
    if (wrapped != "a") return "constructor: $wrapped"
    val counts = listOf(Count(1), Count(2))
    if (counts.map(Count::value) != listOf(1, 2)) return "scalar property"
    if (counts.map(Count::next) != listOf(2, 3)) return "scalar member"
    if (call(Id("x"), Id::value) != "x") return "carrier argument"
    if (call(Count(4), Count::next) != 5) return "scalar carrier argument"
    return "OK"
}
