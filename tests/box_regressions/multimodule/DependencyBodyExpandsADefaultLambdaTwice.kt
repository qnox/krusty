// Two library functions call an inline function leaving its lambda parameter to the default. The
// default lambda is one implementation shared by every expansion, so the second expansion must
// still find the body the first one consumed, on every lane: on Native and Wasm the bodies are
// lowered from the library's KLIB.
// MODULE: lib
inline fun Int.checkedBy(name: String? = null, block: (Int) -> Boolean = { it >= 0 }): Int {
    if (!block(this)) throw IllegalStateException(name ?: "check")
    return this
}

fun first(value: Int): Int = value.checkedBy("first")

fun second(value: Int): Int = value.checkedBy()

fun third(value: Int): String = try {
    value.checkedBy("third").toString()
} catch (e: IllegalStateException) {
    e.message ?: "none"
}

object Registry {
    val size: Int = 3.checkedBy("registry")
}

class Holder(val count: Int) {
    val checked: Int = count.checkedBy()
}

// MODULE: main(lib)
fun box(): String {
    if (first(1) != 1) return "first: ${first(1)}"
    if (second(2) != 2) return "second: ${second(2)}"
    if (third(3) != "3") return "third: ${third(3)}"
    if (third(-1) != "third") return "third failing: ${third(-1)}"
    if (Registry.size != 3) return "registry: ${Registry.size}"
    if (Holder(4).checked != 4) return "holder: ${Holder(4).checked}"
    return try {
        second(-5)
        "second did not throw"
    } catch (e: IllegalStateException) {
        if (e.message == "check") "OK" else "message: ${e.message}"
    }
}
