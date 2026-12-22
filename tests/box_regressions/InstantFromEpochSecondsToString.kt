// Formatting an Instant runs the stdlib's `formatIso`, whose serialized body holds a composite with
// no origin. On Native and Wasm that body is lowered from the stdlib KLIB.
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

@OptIn(ExperimentalTime::class)
fun box(): String {
    val text = Instant.fromEpochSeconds(86400L).toString()
    if (text != "1970-01-02T00:00:00Z") return "format: $text"
    return "OK"
}
