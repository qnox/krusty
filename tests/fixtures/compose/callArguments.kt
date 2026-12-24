// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable call that is an argument of another composable call is a call of the body like a
// statement one: it takes the composer and its `$changed` bits, and its source information lists it.
// FILE: callArguments.kt
package screens

import androidx.compose.runtime.Composable

@Composable
fun Next(value: Int): Int = value + 1

@Composable
fun Show(text: String, count: Int) {}

@Composable
fun Screen(label: String, count: Int) {
    Show(label, Next(count))
    Show(label + "!", Next(Next(count)))
    Show(label.repeat(Next(1)), 2)
    val total = Next(Next(count) + Next(1))
    Show(label, 3)
}

// FILE: box.kt
package screens

fun box(): String = "OK"
