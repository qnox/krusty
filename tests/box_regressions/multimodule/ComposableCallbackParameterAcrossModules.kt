// WITH_STDLIB
// WITH_COMPOSE
// TARGET_BACKEND: JVM, NATIVE, WASM_JS
// PLATFORM-SPECIFIC: the Compose runtime publishes no wasm-wasi KLIB, so the program stays out of that lane.
// A library function takes a composable callback; the consumer module passes a lambda that makes a
// composable call. The lambda compiles and runs as composable only when the library publishes the
// callback parameter's composable annotation.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

val log = ArrayList<String>()

@Composable
fun Leaf(name: String) {
    log.add("Leaf($name)")
}

@Composable
fun Host(content: @Composable () -> Unit) {
    log.add("Host")
    content()
}

@Composable
fun HostWithReceiver(label: String, content: @Composable String.() -> Unit) {
    label.content()
}

// MODULE: main(lib)
// FILE: main.kt
package main

import androidx.compose.runtime.AbstractApplier
import androidx.compose.runtime.BroadcastFrameClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Composition
import androidx.compose.runtime.Recomposer
import lib.Host
import lib.HostWithReceiver
import lib.Leaf
import lib.log
import kotlin.coroutines.Continuation
import kotlin.coroutines.startCoroutine

@Composable
fun Screen() {
    Host { Leaf("plain") }
    HostWithReceiver("label") { Leaf(this) }
}

object NoApplier : AbstractApplier<Unit>(Unit) {
    override fun insertTopDown(index: Int, instance: Unit) {}
    override fun insertBottomUp(index: Int, instance: Unit) {}
    override fun remove(index: Int, count: Int) {}
    override fun move(from: Int, to: Int, count: Int) {}
    override fun onClear() {}
}

fun box(): String {
    val clock = BroadcastFrameClock()
    val recomposer = Recomposer(clock)
    val loop: suspend () -> Unit = { recomposer.runRecomposeAndApplyChanges() }
    loop.startCoroutine(Continuation(clock) {})
    val composition = Composition(NoApplier, recomposer)
    composition.setContent { Screen() }
    if (log != listOf("Host", "Leaf(plain)", "Leaf(label)")) return "FAIL: $log"
    composition.dispose()
    recomposer.cancel()
    return "OK"
}
