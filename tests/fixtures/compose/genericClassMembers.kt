// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable member of a generic class takes its class's type parameters as it declares them: a
// parameter typed by one is compared at run time, as a type whose stability only the running
// code decides, and a call through the generic interface passes the same.
// FILE: genericClassMembers.kt
package generic

import androidx.compose.runtime.Composable

interface Renderer<T> {
    @Composable fun render(value: T)
    @Composable fun renderAll(values: List<T>)
}

class Recorder<T>(private val record: (Any?) -> Unit) : Renderer<T> {
    @Composable override fun render(value: T) {
        record(value)
    }

    @Composable override fun renderAll(values: List<T>) {
        record(values)
    }
}

class StringRecorder(private val record: (String) -> Unit) : Renderer<String> {
    @Composable override fun render(value: String) {
        record(value)
    }

    @Composable override fun renderAll(values: List<String>) {
        record(values.size.toString())
    }
}

@Composable
fun renderThrough(renderer: Renderer<String>, value: String) {
    renderer.render(value)
    renderer.renderAll(listOf(value))
}

fun box(): String = "OK"
