// API_VERSION: 2.3
// MODULE: library
// FILE: labels.kt
package apiLabels

@SinceKotlin("2.4")
val Int.label: String get() = "new"

val Number.label: String get() = "old"

// MODULE: main(library)
// FILE: main.kt
package apiLabels

fun box(): String {
    val selected = 1.label
    return if (selected == "old") "OK" else selected
}
