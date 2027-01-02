// An enum constant with a body is its own class and calls the enum's private constructor through
// an accessor, also when that constructor takes a value class.

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val i: Int)

enum class En(val v: V) {
    A(V(1)),
    B(V(2)) {
        override fun name2() = "bb${v.i}"
    };

    open fun name2() = "a${v.i}"
}

fun box(): String {
    val got = En.A.name2() + En.B.name2()
    return if (got == "a1bb2") "OK" else got
}
