// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// JVM_TARGET: 11
// PLATFORM-SPECIFIC: the concatenation is compared with kotlinc's class bytes, which only the JVM
// backend writes.
// A template part read from a `MutableState<Int>` is the erased `Object` its getter returns, as
// kotlinc passes it: `makeConcatWithConstants(String, Object)`, with no `Number` cast and no
// `intValue`.
// FILE: screen.kt
package app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember

private val state = mutableStateOf(0)

@Composable
fun Read(output: MutableList<String>) {
    val cached = remember { "cached" }
    output.add("$cached:${state.value}")
}

fun plain(): String = "v:${state.value}"

// FILE: recorder.kt
package app

fun box(): String = "OK"
