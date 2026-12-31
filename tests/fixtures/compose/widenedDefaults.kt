// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// FILE: widenedDefaults.kt
package sample

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable

@Stable
interface Decoration

object Plain : Decoration

fun render(decoration: Decoration) {}

@Composable
fun Screen(decoration: Decoration = Plain) {
    render(decoration)
}

fun box(): String = "OK"
