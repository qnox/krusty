// A dependency extension whose result formal nothing in its receiver or arguments fixes stays open
// for the enclosing call, as a top-level callee's does, so `a.read()` as an argument takes `T` from
// the parameter it fills even where the enclosing function's return type is inferred.
// MODULE: lib
class Box(val value: Any)

@Suppress("UNCHECKED_CAST")
fun <T> Box.read(): T = value as T

// MODULE: main(lib)
fun describe(flag: Boolean, count: Int) = "$flag/$count"

private fun render(box: Box, other: Box) = describe(box.read(), other.read())

fun box(): String {
    val rendered = render(Box(true), Box(7))
    return if (rendered == "true/7") "OK" else rendered
}
