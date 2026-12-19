// A dependency body that constructs a class private to its library file extending a class of the
// standard library (`IllegalArgumentException`) runs it as that class: the superclass constructor
// receives the message, and a handler for the base catches it. On Native and Wasm the body is
// lowered from the library's KLIB.
// MODULE: lib
private class Rejected(message: String) : IllegalArgumentException(message)

fun reject(message: String): Nothing = throw Rejected(message)

fun rejectedMessage(message: String): String? =
    try {
        reject(message)
    } catch (e: IllegalArgumentException) {
        e.message
    }

// MODULE: main(lib)
fun box(): String {
    val message = rejectedMessage("bad input")
    if (message != "bad input") return "message: $message"
    return "OK"
}
