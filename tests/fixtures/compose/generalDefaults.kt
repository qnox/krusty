// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A default argument that is neither a constant nor an object nor read from a parameter is not
// static either: the group evaluates it in a defaults group of its own, and a recomposition that
// keeps the defaults reuses it.
// PLATFORM-SPECIFIC: JVM bytes are compared with kotlinc's, and a `java.lang.reflect.Proxy`
// composer observes the group.
// FILE: generalDefaults.kt
package screens

import androidx.compose.runtime.Composable

fun compute(): Int = 4

@Composable
fun Show(text: String, size: Int) {
    println(text + size)
}

@Composable
fun Called(label: String, size: Int = compute()) {
    Show(label, size)
}

@Composable
fun Listed(label: String, items: List<String> = emptyList()) {
    Show(label, items.size)
}

@Composable
fun Both(label: String, size: Int = compute(), count: Int = label.length) {
    Show(label, size + count)
}

@Composable
fun Moded(label: String, tags: List<String> = listOf("a", "b")) {
    Show(label, tags.size)
}

@Composable
fun Mixed(label: String, tags: List<Int> = listOf(compute()), pair: Pair<String, Int> = "k" to 1) {
    Show(label + pair, tags.size)
}

class Tracker(var count: Int)

@Composable
fun Tracked(label: String, trackers: List<Tracker> = listOf(Tracker(1)), pair: Pair<String, Tracker> = "k" to Tracker(2)) {
    Show(label + pair.first, trackers.size)
}

@Composable
fun Unused(label: String, size: Int = compute()) {
    Show(label, 1)
}

@Composable
fun Idle(size: Int = compute()) {}

@Composable
fun Callers(label: String) {
    Unused(label)
    Idle()
    Tracked(label)
    Called(label)
    Called(label, 9)
    Listed(label)
    Moded(label)
    Mixed(label)
    Both(label, count = 2)
}

fun box(): String = "OK"
