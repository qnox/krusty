// API_VERSION: 2.4
// MODULE: lib
// FILE: lib.kt
package probe

@SinceKotlin("2.5")
val String.marker: String
    get() = "newer"

val CharSequence.marker: String
    get() = "older"

// MODULE: main(lib)
// FILE: main.kt
package probe

fun box(): String = if ("x".marker == "older") "OK" else "x".marker
