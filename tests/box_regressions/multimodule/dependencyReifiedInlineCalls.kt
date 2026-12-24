// MODULE: library
// FILE: Library.kt
package fixture

inline fun <reified T> isA(value: Any?): Boolean = value is T

inline fun <reified T> castOrNull(value: Any?): T? = value as? T

inline fun <reified T> countOf(values: List<Any?>): Int {
    var count = 0
    for (value in values) if (isA<T>(value)) count += 1
    return count
}

fun describe(values: List<Any?>): String {
    val strings = countOf<String>(values)
    val ints = countOf<Int>(values)
    val first = castOrNull<String>(values.firstOrNull())
    val typed = values.filterIsInstance<CharSequence>().size
    return "$strings/$ints/$first/$typed/${isA<Int?>(null)}/${isA<Int>(null)}"
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val mixed = describe(listOf("a", 1, "b", 2.0, 3))
    if (mixed != "2/2/a/2/true/false") return "mixed $mixed"
    val numbers = describe(listOf(1, null))
    return if (numbers == "0/1/null/0/true/false") "OK" else "numbers $numbers"
}
