class Marker(val value: String)

inline fun <reified T : Any> Any?.castOrNull(): T? = this as? T

// A conditional with a `null` branch on the left of an elvis takes the elvis's expectation for its
// generic branch: `T` is `Marker`, not the `Nothing` of the `null` sibling.
fun viaIf(source: Any, skip: Boolean): Marker =
    (if (skip) null else source.castOrNull()) ?: Marker("fallback")

fun box(): String {
    if (viaIf(Marker("m"), false).value != "m") return "FAIL cast"
    if (viaIf(Marker("m"), true).value != "fallback") return "FAIL skipped"
    if (viaIf("not a marker", false).value != "fallback") return "FAIL not a marker"
    return "OK"
}
