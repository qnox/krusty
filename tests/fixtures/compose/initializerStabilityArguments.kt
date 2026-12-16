// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A captured `val` declared as an interface and initialized with a class instance is as stable as
// that class: kotlinc reads the stability of a local from its initializer, so the call's `$changed`
// bits take it from the class's `$stable` field, not from the interface the value is declared as.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

open class Host {
    open fun onCreate(state: String?) {}
}

fun Host.setContent(content: @Composable () -> Unit) {}

interface Renderer<T> {
    fun name(): String
}

class StringRenderer(private val label: String) : Renderer<String> {
    override fun name(): String = label
}

@Composable
fun Show(renderer: Renderer<String>, text: String) {}

// MODULE: main(lib)
// FILE: activity.kt
package app

import lib.Host
import lib.Renderer
import lib.Show
import lib.StringRenderer
import lib.setContent

class Activity : Host() {
    override fun onCreate(state: String?) {
        val renderer: Renderer<String> = StringRenderer("r")
        // A `var` keeps its declared type's stability, even when it is never reassigned.
        var mutable: Renderer<String> = StringRenderer("m")
        setContent {
            Show(renderer, "OK")
            Show(mutable, "var")
        }
    }
}

fun box(): String = "OK"
