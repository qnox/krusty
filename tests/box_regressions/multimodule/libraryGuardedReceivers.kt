// MODULE: lib
// FILE: GuardedReceivers.kt
package probes

fun direct(value: Any?): String? = value?.toString()
fun nested(value: Any?): String = value?.toString() ?: "missing"
fun chained(value: Any?): Int? = value?.toString()?.hashCode()

// MODULE: main(lib)
// FILE: box.kt
import probes.chained
import probes.direct
import probes.nested

fun box(): String {
    if (direct(null) != null || direct(42) != "42") return "direct"
    if (nested(null) != "missing" || nested(42) != "42") return "Elvis"
    if (chained(null) != null || chained("") != 0) return "chained"
    return "OK"
}
