// A crossinline lambda that takes a parameter and captures a local is lifted into the object's own
// captures; the superclass constructor argument must still read its own parameter.
open class Base<T>(val v: T)

inline fun <T> mk(init: T, crossinline f: (String) -> Unit) = object : Base<T>(init) { fun call() = f("x") }

fun box(): String {
    val p = "cap"
    val o = mk("init") { p.length }
    return if (o.v == "init") "OK" else "got:" + o.v
}
