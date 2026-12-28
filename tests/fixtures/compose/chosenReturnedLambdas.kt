// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A function that is not composable returns the composable lambda an `if` chooses: each branch's
// lambda is wrapped as the lambda of a function that returns it directly is.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

@Composable
fun Label(text: String) {}

// MODULE: main(lib)
// FILE: chosenReturnedLambdas.kt
package app

import androidx.compose.runtime.Composable
import lib.Label

fun chosen(flag: Boolean): @Composable () -> Unit = if (flag) {
    { Label("yes") }
} else {
    { Label("no") }
}

fun chosenCapturing(flag: Boolean, text: String): @Composable () -> Unit {
    return if (flag) {
        { Label(text) }
    } else {
        { Label("fixed") }
    }
}

// FILE: box.kt
package app

fun box(): String = "OK"
