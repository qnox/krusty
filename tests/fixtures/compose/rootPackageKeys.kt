// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A declaration of the root package is keyed under `pkg-<root>`, as kotlinc's durable key path
// spells the file's package when it has none, so the keys of its functions and of the lambdas they
// pass differ from those of a named package.
// FILE: rootPackageKeys.kt
import androidx.compose.runtime.Composable

fun keep(content: @Composable () -> Unit) {}

@Composable
fun Label(text: String) {}

@Composable
fun Screen(title: String) {
    Label(title)
}

fun enter() {
    keep { Label("static") }
}

// FILE: box.kt
fun box(): String = "OK"
