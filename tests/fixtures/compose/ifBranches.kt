// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable call in the branch of an `if` statement gets a group of its own, so the runtime can
// tell a branch that ran from one that did not; a branch that does not run skips to its group end.
// FILE: ifBranches.kt
package screens

import androidx.compose.runtime.Composable

@Composable
fun Leaf() {
}

@Composable
fun Choice(flag: Boolean) {
    if (flag) {
        Leaf()
    }
}

@Composable
fun Either(flag: Boolean) {
    if (flag) {
        Leaf()
    } else {
        Leaf()
        Leaf()
    }
}

@Composable
fun Label(text: String) {
}

@Composable
fun Mixed(flag: Boolean) {
    if (flag) {
        println("plain")
    } else {
        Leaf()
    }
}

@Composable
fun Around(flag: Boolean, text: String) {
    Leaf()
    if (flag) {
        Label(text)
        println(text)
    }
    Leaf()
}

@Composable
fun Bare(flag: Boolean) {
    if (flag) Leaf()
}

@Composable
fun Silent(flag: Boolean) {
    if (flag) {
        println("only plain")
    }
}

@Composable
fun Chain(first: Boolean, second: Boolean) {
    if (first) {
        Leaf()
    } else if (second) {
        Leaf()
    }
}

@Composable
fun Ladder(first: Boolean, second: Boolean) {
    if (first) {
        Leaf()
    } else if (second) {
        println("plain")
    } else {
        Leaf()
    }
}

// FILE: box.kt
package screens

fun box(): String = "OK"
