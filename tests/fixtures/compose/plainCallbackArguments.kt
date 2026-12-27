// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A lambda a composable call passes to a parameter that is not composable is kept in the
// composition, recreated when a parameter it captures differs; a callback the caller received is
// passed on as the value it is. A function's own composable callees are called like a library's.
// FILE: screen.kt
package app

import androidx.compose.runtime.Composable

val log = StringBuilder()

@Composable
fun Button(onClick: () -> Unit, content: @Composable () -> Unit) {
    content()
}

@Composable
fun Label(text: String) {
    log.append(text)
}

@Composable
fun Forwarding(onClick: () -> Unit) {
    Button(onClick) { Label("forwarded") }
}

@Composable
fun Capturing(first: String, second: Int) {
    Button({ log.append(first).append(second) }) { Label("capturing") }
    Button({ log.append(second) }) { Label("one") }
    Button({ log.append("none") }) { Label("none") }
}

fun box(): String = "OK"
