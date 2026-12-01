// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// JVM_TARGET: 11
// PLATFORM-SPECIFIC: the expansion is compared with kotlinc's class bytes, which only the JVM
// backend writes.
// A call of the runtime's `remember` with only a calculation is expanded in place, as kotlinc's
// plugin expands it: the caller's own source-information markers bracket
// `$composer.cache(false, calculation)`, whether the value is read directly or through a `by`
// delegate.
// FILE: screen.kt
package app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember

val log = StringBuilder()

@Composable
fun Counter(label: String) {
    val items = remember { listOf(1, 2) }
    log.append(label).append(items.size)
}

@Composable
fun Twice() {
    val first = remember { 1 }
    val second = remember { "two" }
    log.append(first).append(second)
}

@Composable
fun Delegated() {
    val count by remember { mutableStateOf(3) }
    log.append(count)
}

// FILE: recorder.kt
package app

fun box(): String = "OK"
