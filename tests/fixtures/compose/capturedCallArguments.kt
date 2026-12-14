// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable lambda calls members on, and passes, values of the function that writes it that are
// not its parameters: a local, and a library class whose stability is decided when the code runs.
// The callee compares each such argument itself, and the call's `$changed` bits take the class's
// stability from its `$stable` field.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

open class Host {
    open fun onCreate(state: String?) {}
}

fun Host.setContent(content: @Composable () -> Unit) {}

class Printer {
    @Composable
    fun render(label: String) {}

    @Composable
    fun count(): Int = 3
}

@Composable
fun Show(text: String, size: Int) {}

// MODULE: main(lib)
// FILE: activity.kt
package app

import lib.Host
import lib.Printer
import lib.Show
import androidx.compose.runtime.Composable
import lib.setContent

class Activity : Host() {
    override fun onCreate(state: String?) {
        val printer = Printer()
        val label = state ?: "none"
        setContent {
            printer.render("item")
            printer.render(label)
            Show(label, 1)
        }
    }
}

fun box(): String = "OK"
