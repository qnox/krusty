// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// MODULE: tools
// FILE: tools.kt
package tools

class Formatter {
    inline fun format(crossinline block: (String) -> String): String = block("raw")
}

// MODULE: main(tools)
// FILE: screen.kt
package screen

import androidx.compose.runtime.Composable
import tools.Formatter

@Composable
fun Label(text: String) {}

@Composable
fun Greeting(name: String) {
    Label(name + Formatter().format { "value: $it" })
}

fun box(): String = "OK"
