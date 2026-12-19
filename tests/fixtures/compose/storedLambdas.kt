// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable function value is typed as the function the transform makes of it wherever its type
// is written: a function that returns one, or only hands one back, carries the composer parameters
// in the type.
// FILE: storedLambdas.kt
package screens

import androidx.compose.runtime.Composable

fun store(content: @Composable () -> Unit): @Composable () -> Unit = content

fun storeWithReceiver(content: @Composable String.() -> Unit): @Composable String.() -> Unit = content

fun box(): String = "OK"
