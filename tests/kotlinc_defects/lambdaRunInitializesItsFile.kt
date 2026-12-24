// FILE: log.kt
var l = ""

fun log(a: String) {
    l += a + ";"
}

// FILE: lib.kt
val initialized = run {
    log("initialized")
    1
}

class Holder {
    val lambda: () -> Unit = { log("lambda") }
}

// FILE: main.kt
fun box(): String {
    log("S")
    val holder = Holder()
    log("built")
    holder.lambda()
    log("called")
    return l
}
