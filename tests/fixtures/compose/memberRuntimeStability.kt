// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A member call's `$changed` stability entries follow the tracked order, the declared arguments
// before the dispatch receiver: a parameter of a class from another module compiled with Compose
// has a stability only known when the function runs, and it is the argument's, not the receiver's.
// MODULE: lib
// FILE: lib.kt
package lib

class Point(val x: Int, val y: Int)

// MODULE: main(lib)
// FILE: screens.kt
package screens

import androidx.compose.runtime.Composable
import lib.Point

class Panel {
    @Composable
    fun Show(p: Point) {
        println(p.x)
    }
}

@Composable
fun Screen(panel: Panel, p: Point) {
    panel.Show(p)
}

// FILE: box.kt
package screens

fun box(): String = "OK"
