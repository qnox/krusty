// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A lambda `ComposerLambdaMemoization` leaves as written stays a plain lambda of the composable
// function, numbered before the function's own recomposition lambda: one that captures a `var`, one
// annotated `@DontMemoize` in the trailing and the parenthesized form, and several in one function.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

fun hold(block: () -> Unit) {}

@Composable
fun Label(text: String) {}

// MODULE: main(lib)
// FILE: unmemoized.kt
package app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DontMemoize
import lib.Label
import lib.hold

@Composable
fun Counter() {
    var count = 0
    hold { count += 1 }
    Label("counter")
}

@Composable
fun Several(text: String) {
    var shown = text
    hold { shown = "$shown!" }
    hold { println(shown) }
    Label(text)
}

@Composable
fun Annotated(text: String) {
    hold @DontMemoize { println(text) }
    hold(@DontMemoize { })
    Label(text)
}

// FILE: box.kt
package app

fun box(): String = "OK"
