// A property of an annotation instance a dependency module constructed is read through the
// dependency's own accessor: an annotation has no implementor to look an override up in.
// MODULE: lib
package lib

annotation class C(val x: Int = 1, val s: String = "d")

// MODULE: main(lib)
import lib.*

fun box(): String {
    val c = C()
    if (c.x != 1) return "Fail x"
    if (c.s != "d") return "Fail s"
    val d = C(7, "e")
    if (d.x != 7 || d.s != "e") return "Fail explicit"
    return "OK"
}
