// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A default written with an arithmetic operator is static only when the operator is a `kotlin`
// declaration (or `@Stable`), its result type is known stable and every operand is static. A `List`
// is an interface whose stability is decided when it runs, so appending to one is computed in a
// defaults group of its own, as `listOf("a")` alone would be static.
// PLATFORM-SPECIFIC: JVM bytes are compared with kotlinc's, and a `java.lang.reflect.Proxy`
// composer observes the group.
// FILE: operatorDefaults.kt
package screens

import androidx.compose.runtime.Composable

fun compute(): Int = 4

@Composable
fun Show(text: String, size: Int) {
    println(text + size)
}

@Composable
fun Appended(label: String, items: List<String> = listOf("a") + "b") {
    Show(label, items.size)
}

@Composable
fun Callers(label: String) {
    Appended(label)
}

fun box(): String = "OK"
