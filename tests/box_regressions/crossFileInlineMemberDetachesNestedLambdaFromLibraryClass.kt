// FILE: Library.kt

class Host {
    inline fun inner(crossinline body: (Int) -> Unit) {
        object { fun run() = body(1) }.run()
    }

    inline fun outer(crossinline body: (Int) -> Unit) {
        inner { body(it) }
    }
}
// FILE: Consumer.kt

fun box(): String {
    var result = "FAIL"
    Host().outer { result = "OK" }
    return result
}
