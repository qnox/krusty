// A library body proves a value non-null with `require(value != null)` and then uses it as
// non-null: `require` declares `returns() implies value`, so the later reads are bare reads, in a
// member, a top-level function and an inline function.
// MODULE: lib
// FILE: Library.kt
package props

class PropertyWithDefault<T : Any>(private val read: () -> T?) {
    fun fromField(default: T?): T {
        require(default != null) { "a default is required" }
        return read() ?: default
    }
}

fun lengthOf(text: String?): Int {
    require(text != null)
    return text.length
}

inline fun <T : Any> orElse(value: T?, other: T?): T {
    require(other != null) { "no alternative" }
    return value ?: other
}

// MODULE: main(lib)
// FILE: main.kt
import props.*

fun box(): String {
    val missing = PropertyWithDefault<String> { null }
    if (missing.fromField("d") != "d") return "default ${missing.fromField("d")}"
    val present = PropertyWithDefault<String> { "r" }
    if (present.fromField("d") != "r") return "read"
    if (lengthOf("four") != 4) return "length"
    if (orElse<String>(null, "x") != "x" || orElse("y", "x") != "y") return "orElse"
    try {
        lengthOf(null)
        return "no exception"
    } catch (e: IllegalArgumentException) {
    }
    return "OK"
}
