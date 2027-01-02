// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable function with a vararg parameter keeps the array as a tracked parameter: the
// function takes its composer and `$changed` bits after the array, and a call passes the array
// the arguments pack into.
// FILE: varargParameters.kt
package screens

import androidx.compose.runtime.Composable

@Composable
fun Show(vararg labels: String) {}

@Composable
fun Mixed(count: Int, vararg labels: String) {}

@Composable
fun Count(vararg values: Int): Int = values.size

@Composable
fun Reads(prefix: String, vararg labels: String) {
    val size = labels.size + prefix.length
    Show(prefix)
}

class Holder {
    @Composable
    fun Row(vararg labels: String) {}
}

@Composable
fun Screen(label: String, holder: Holder) {
    Show()
    Show(label)
    Show(label, "other")
    Mixed(1, label, "other")
    Show(*arrayOf(label, "spread"))
    Count(1, 2, 3)
    Reads(label, "x")
    holder.Row(label)
}

// FILE: box.kt
package screens

fun box(): String = "OK"
