// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable call that is an argument of a call that is not composable (a function, a
// constructor, a library function, a template) is a call of the body like a statement one: it takes
// the composer and its `$changed` bits, and its source information lists it, operands before the
// call they feed.
// FILE: callsAsCallArguments.kt
package screens

import androidx.compose.runtime.Composable

class Box(val a: Int, val b: Int)

fun record(value: Any) {}

@Composable
fun Next(value: Int): Int = value + 1

@Composable
fun Name(value: Int): String = "n$value"

@Composable
fun Screen(count: Int) {
    record(Next(count))
    val box = Box(Next(1), Next(count))
    record(listOf(Name(1), Name(count)))
    record("text ${Name(3)}")
    if (count > 1) {
        record(Next(10))
    }
}

@Composable
fun Content(count: Int, content: @Composable () -> Unit) {
    content()
    record(Next(count))
}

// FILE: box.kt
package screens

fun box(): String = "OK"
