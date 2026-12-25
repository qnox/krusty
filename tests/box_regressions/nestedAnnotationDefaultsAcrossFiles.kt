// A nested annotation default declared in one file is built by a construction in another: the
// construction's omitted `Mid` takes `Mid()` with its own default `Leaf()`.
// FILE: decls.kt
package nested

annotation class Leaf()

annotation class Mid(val leaf: Leaf = Leaf())

annotation class Top(val mid: Mid = Mid())

// FILE: use.kt
import nested.*

fun box(): String {
    val top = Top()
    if (top.mid.leaf != Leaf()) return "Fail cross-file"
    return "OK"
}
