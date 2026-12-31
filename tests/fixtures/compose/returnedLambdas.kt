// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A function or a property getter that is not composable returns a composable lambda: a capturing one is
// `composableLambdaInstance(key, true, lambda)` built where it is returned, one that captures
// nothing is read from the file's singletons, and the function's result is the composable function
// value kotlinc retypes it to.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

@Composable
fun Label(text: String) {}

// MODULE: main(lib)
// FILE: returnedLambdas.kt
package app

import androidx.compose.runtime.Composable
import lib.Label

fun capturing(text: String): @Composable () -> Unit = { Label(text) }

fun fixed(): @Composable () -> Unit {
    return { Label("fixed") }
}

val content: @Composable () -> Unit
    get() = { Label("property") }

// FILE: box.kt
package app

fun box(): String = "OK"
