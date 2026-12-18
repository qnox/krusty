// WITH_COMPOSE
// TARGET_BACKEND: JVM_IR, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: the Compose runtime publishes no wasm-wasi KLIB, so the program stays out of that lane.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

var leafCalls = 0

@Composable
fun Leaf() {
    leafCalls++
}

class Slot(val content: @Composable () -> Unit)

fun store(content: @Composable () -> Unit): Slot = Slot(content)

fun storeWithReceiver(content: @Composable String.() -> Unit): @Composable String.() -> Unit = content

// MODULE: main(lib)
// FILE: main.kt
package main

import androidx.compose.runtime.Composable
import lib.Leaf
import lib.Slot
import lib.store
import lib.storeWithReceiver

fun box(): String {
    // A composable call inside these lambdas compiles only when the library publishes the callback
    // parameter's composable annotation: an unannotated function type would reject it.
    val slot: Slot = store { Leaf() }
    val stored: @Composable () -> Unit = slot.content
    val withReceiver = storeWithReceiver { Leaf() }
    if (stored == null || withReceiver == null) return "Fail: callbacks were not stored"
    return "OK"
}
