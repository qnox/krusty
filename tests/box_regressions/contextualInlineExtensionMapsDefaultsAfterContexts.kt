// FILE: lib.kt
// LANGUAGE: +ContextParameters
package lib
class Offset(val value: Int)
class Marker
context(offset: Offset, marker: Marker)
inline fun Int.total(left: Int = 1, right: Int = 2) = this + left + right + offset.value
// FILE: main.kt
// LANGUAGE: +ContextParameters
import lib.*
fun box(): String = with(Offset(3)) {
with(Marker()) { if (4.total() == 10) "OK" else "fail" }
}
