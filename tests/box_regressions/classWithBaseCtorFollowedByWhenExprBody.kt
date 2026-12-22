
open class Base(val tag: String)

class Sub: Base("OK")

fun classify(n: Int): String = when (n) {
    0 -> "zero"
    else -> "other"
}

fun box(): String {
    val s = Sub()
    classify(1)
    return s.tag
}
