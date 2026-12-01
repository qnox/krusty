// WITH_STDLIB
// MODULE: a
// FILE: A.kt
package a

fun greeting(name: String): String = "Hello, $name"

inline fun <T> twice(value: T, combine: (T, T) -> T): T = combine(value, value)

// MODULE: b(a)
// FILE: B.kt
package b

fun greetTwice(name: String): String = a.twice(a.greeting(name)) { first, second -> "$first; $second" }

fun sumTwice(value: Int): Int = a.twice(value) { first, second -> first + second }

// MODULE: main(b)
// FILE: Main.kt
fun box(): String {
    val greeted = b.greetTwice("K")
    if (greeted != "Hello, K; Hello, K") return "greetTwice: $greeted"
    val summed = b.sumTwice(21)
    if (summed != 42) return "sumTwice: $summed"
    return "OK"
}
