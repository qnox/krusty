// FILE: log.kt
var l = ""

fun log(a: String) {
    l += a + ";"
}

// FILE: eager.kt
@OptIn(kotlin.ExperimentalStdlibApi::class)
@EagerInitialization
val eager = run {
    log("eager")
    1
}

// FILE: lazy.kt
val lazy = run {
    log("lazy")
    1
}

// FILE: main.kt
fun box(): String {
    if (l != "eager;") return "at the start: $l"
    if (lazy != 1) return "lazy: $lazy"
    if (l != "eager;lazy;") return "after the lazy read: $l"
    return "OK"
}
