// MODULE: lib
// FILE: Library.kt
package fixtures

interface Sink {
    fun close(cause: Throwable? = null): Boolean
}

class Impl : Sink {
    override fun close(cause: Throwable?): Boolean = cause == null
}

class Inverting : Sink {
    override fun close(cause: Throwable?): Boolean = cause != null
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    val sink: Sink = Impl()
    if (!sink.close()) return "Fail impl"
    val inverting: Sink = Inverting()
    if (inverting.close()) return "Fail inverting"
    if (!inverting.close(RuntimeException("x"))) return "Fail supplied"
    return "OK"
}
