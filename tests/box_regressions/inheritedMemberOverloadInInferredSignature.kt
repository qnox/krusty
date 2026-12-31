open class A {
    open fun h(x: Int) = 1
}

open class B : A() {
    open fun h(x: Long) = 2L
}

class C : B()

fun inferred(x: C) = if (x != null) x.h(1) else 0

fun inferredPlain(x: B) = x.h(1)

fun explicit(x: C): Int = x.h(1)

fun box(): String {
    val c = C()
    if (inferred(c) != 1) return "inferred: ${inferred(c)}"
    if (inferredPlain(c) != 1) return "plain: ${inferredPlain(c)}"
    if (explicit(c) != 1) return "explicit: ${explicit(c)}"
    if (c.h(1L) != 2L) return "long: ${c.h(1L)}"
    return "OK"
}
