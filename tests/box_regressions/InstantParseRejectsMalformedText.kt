// Parsing malformed text throws the stdlib's file-private `InstantFormatException`, a class that
// extends `IllegalArgumentException`. On Native and Wasm the class is lowered from the stdlib KLIB
// and delegates to the runtime's exception constructor.
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

@OptIn(ExperimentalTime::class)
fun box(): String {
    try {
        Instant.parse("not an instant")
        return "parse accepted malformed text"
    } catch (e: IllegalArgumentException) {
        if (e.message.isNullOrEmpty()) return "the exception has no message"
    }
    return "OK"
}
