// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A call of a library composable passes a plain, non-composable callback parameter like any
// function-typed argument: the lambda is an ordinary one, not a composable lambda.
// MODULE: lib
// FILE: lib.kt
package lib

import androidx.compose.runtime.Composable

val log = StringBuilder()

@Composable
fun Button(onClick: () -> Unit, content: @Composable () -> Unit) {
    log.append("button;")
    onClick()
    content()
}

@Composable
fun Field(onChange: (String) -> Unit, value: String) {
    log.append("field $value;")
    onChange(value + "!")
}

@Composable
fun Label(text: String) {
    log.append("label $text;")
}

// MODULE: main(lib)
// FILE: screen.kt
package app

import androidx.compose.runtime.Composable
import lib.Button
import lib.Field
import lib.Label
import lib.log

@Composable
fun Screen(title: String) {
    Button({ log.append("click;") }) { Label(title) }
    Field({ log.append("changed $it$title;") }, title)
}

// FILE: box.kt
package app

import androidx.compose.runtime.Composer
import lib.log

fun box(): String {
    val screen = Class.forName("app.ScreenKt")
        .getMethod("Screen", String::class.java, Composer::class.java, Integer.TYPE)
    return if (screen.parameterCount == 3) "OK" else "fail"
}
