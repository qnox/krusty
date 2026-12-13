// WITH_STDLIB
// MODULE: library
// FILE: Library.kt
package library

fun fromBranch(values: List<String>?): String =
    if (values != null && values.size > 0) values[0] else "-"

fun afterGuard(values: List<String>?): String {
    if (values == null) return "-"
    return values[0]
}

fun throughSafeCall(values: List<String>?): String = values?.get(0) ?: "-"

// MODULE: main(library)
// FILE: Main.kt
import library.afterGuard
import library.fromBranch
import library.throughSafeCall

fun box(): String {
    val actual = listOf(
        fromBranch(null), fromBranch(emptyList()), fromBranch(listOf("first")),
        afterGuard(null), afterGuard(listOf("second")),
        throughSafeCall(null), throughSafeCall(listOf("third")),
    )
    return if (actual == listOf("-", "-", "first", "-", "second", "-", "third")) "OK" else actual.toString()
}
