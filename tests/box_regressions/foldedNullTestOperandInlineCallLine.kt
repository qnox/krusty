class Marker(val value: String)

inline fun <reified T : Any> Any?.castOrNull(): T? = this as? T

inline fun <T : Any> pass(value: T?): T? = value

// kotlinc declares an elvis's or a safe call's temporary inside the null test of its fold, so an
// inline call in the left value restores the call-site line where the inlined code ends.
fun elvisIf(source: Any, use: Boolean): Marker =
    (if (use) source.castOrNull() else null) ?: Marker("fallback")

fun elvisWhen(source: Any, key: String): Marker =
    (when (key) {
        "marker" -> source.castOrNull()
        else -> null
    }) ?: Marker("fallback")

fun elvisPassed(marker: Marker?, use: Boolean): Marker =
    (if (use) pass(marker) else marker) ?: Marker("fallback")

fun elvisChain(source: Any, key: String): Marker =
    source.castOrNull()
        ?: when (key) {
            "a", "b" -> Marker("from $key").castOrNull()
            else -> null
        }
        ?: throw IllegalArgumentException(key)

fun safeCallIf(source: Any, use: Boolean): String? =
    (if (use) source.castOrNull<Marker>() else null)?.value

fun box(): String {
    if (elvisIf(Marker("m"), true).value != "m") return "FAIL elvisIf"
    if (elvisIf(Marker("m"), false).value != "fallback") return "FAIL elvisIf null"
    if (elvisWhen(Marker("w"), "marker").value != "w") return "FAIL elvisWhen"
    if (elvisWhen(Marker("w"), "other").value != "fallback") return "FAIL elvisWhen null"
    if (elvisPassed(Marker("p"), true).value != "p") return "FAIL elvisPassed"
    if (elvisPassed(null, true).value != "fallback") return "FAIL elvisPassed null"
    if (elvisChain("not a marker", "a").value != "from a") return "FAIL elvisChain"
    if (safeCallIf(Marker("s"), true) != "s") return "FAIL safeCallIf"
    if (safeCallIf(Marker("s"), false) != null) return "FAIL safeCallIf null"
    return "OK"
}
