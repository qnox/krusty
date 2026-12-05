// MODULE: lib
// FILE: InlineTemporaries.kt
package probes

inline fun render(value: String?): String = value ?: "missing"
fun combines(a: String?, b: String?): String = render(a) + render(b)
fun surrounding(a: String?, b: String?): String = (a ?: "first") + render(b) + (a ?: "last")

// MODULE: main(lib)
// FILE: box.kt
import probes.combines
import probes.surrounding

fun box(): String {
    if (combines("OK", null) != "OKmissing") return "sibling expansions"
    if (surrounding(null, "OK") != "firstOKlast") return "enclosing temporaries"
    return "OK"
}
