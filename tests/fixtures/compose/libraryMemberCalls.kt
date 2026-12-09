// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// PLATFORM-SPECIFIC: the program is compared with kotlinc's class bytes, which only the JVM
// backend writes.
// A call of a library composable member with a result, and a read of a composable extension
// property, take an object as their receiver: a value the callee need not compare, which the call
// passes with the caller's composer and `$changed`, as a top-level composable does.
// FILE: screen.kt
package app

import androidx.compose.runtime.Composable
import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.safeDrawing

@Composable
fun Screen() {
    val fling = ScrollableDefaults.flingBehavior()
    println(fling)
    val insets = WindowInsets.safeDrawing
    println(insets)
}

// FILE: box.kt
package app

fun box(): String = "OK"
