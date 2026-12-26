// A retained inline body may store and invoke an ordinary checked lambda when spliced from a
// sibling source file.
// FILE: Lib.kt
inline fun makeAndCall(): String {
    val f = { "OK" }
    return f()
}
// FILE: Main.kt
fun box(): String = makeAndCall()
