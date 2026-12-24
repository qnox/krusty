// FILE: lib.kt
inline fun run(func: () -> Int): Int {
    return func()
}

inline fun <T> String.app(f: (String) -> T): T = f(this)

inline fun new(init: (Int) -> Unit): Int = 42
// FILE: main.kt
fun fff(s: String, n: Int = 42) = s

fun reassigned(): Int {
    var f = { -> 0 }
    val get0 = f
    f = { -> 1 }
    return run(get0) + run(f)
}

fun box(): String {
    if (reassigned() != 1) return "reassigned"
    if (new(fun(z: Int) {}) != 42) return "unread"
    if (new { } != 42) return "unread lambda"
    return "OK".app(::fff)
}
