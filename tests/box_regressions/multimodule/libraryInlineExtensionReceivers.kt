// MODULE: lib
// FILE: InlineOperands.kt
package probes

inline fun pair(first: String, second: String): String = "$first:$second"
inline fun String.extend(first: String, second: String): String = "$this:$first:$second"

fun direct(a: String, b: String): String = pair(a, b)
fun extension(a: String, b: String, c: String): String = a.extend(b, c)

// MODULE: main(lib)
// FILE: InlineCaller.kt
package caller

import probes.direct
import probes.extend
import probes.extension as withinLibrary

fun extension(a: String, b: String, c: String): String = a.extend(b, c)

fun box(): String {
    if (direct("first", "second") != "first:second") return "direct"
    if (withinLibrary("receiver", "first", "second") != "receiver:first:second") return "same file"
    if (extension("receiver", "first", "second") != "receiver:first:second") return "dependency"
    return "OK"
}
