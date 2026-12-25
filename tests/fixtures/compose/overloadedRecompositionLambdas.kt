// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// Overloads share the lifting sequence of their name, so each function's recomposition lambda is
// numbered after the lambdas of the overloads written before it and its own: one lambda per
// overload, several in one function, lambdas nested in a lambda, and a composable lambda that
// moves to a singleton.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

@Composable
fun Label(text: String) {}

@Composable
fun Wrap(content: @Composable () -> Unit) {}

// MODULE: main(lib)
// FILE: overloads.kt
package app

import androidx.compose.runtime.Composable
import lib.Label
import lib.Wrap

@Composable
fun Entry(count: Int) {
    Wrap { Label("int") }
}

@Composable
fun Entry(text: String) {
    Wrap { Label(text) }
}

@Composable
fun Entry(flag: Boolean) {
    Wrap { Label("flag") }
}

@Composable
fun Several(count: Int) {
    Wrap { Label("a") }
    Wrap { Label("b") }
}

@Composable
fun Nested(count: Int) {
    Wrap {
        Wrap { Label("inner") }
        Label("outer")
    }
}

// FILE: box.kt
package app

fun box(): String = "OK"
