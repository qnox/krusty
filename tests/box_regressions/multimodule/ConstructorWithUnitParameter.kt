// A library class whose constructor takes a `Unit` value, as a disambiguating parameter, built by
// a library body and by the program.
// MODULE: lib
class Timeout(override val message: String?, cause: Throwable?, unit: Unit) : Exception(message, cause)

fun make(): Exception = Timeout("lib", null, Unit)

// MODULE: main(lib)
fun box(): String {
    if (make().message != "lib") return "lib: ${make().message}"
    val own = Timeout("main", null, Unit)
    if (own.message != "main") return "main: ${own.message}"
    return "OK"
}
