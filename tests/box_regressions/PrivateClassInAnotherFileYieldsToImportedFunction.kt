// WITH_STDLIB
// FILE: use.kt
package p

import q.*

fun box(): String {
    check(ownLabel() == "own")
    return Label("OK").value
}

// FILE: hidden.kt
package p

private class Label(val text: String)

fun ownLabel(): String = Label("own").text

// FILE: visible.kt
package q

class Named(val value: String)

fun Label(text: String): Named = Named(text)
