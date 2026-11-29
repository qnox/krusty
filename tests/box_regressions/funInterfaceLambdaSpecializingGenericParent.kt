// A lambda converted to a `fun interface` whose method specializes a generic parent's abstract
// method: the object answers the method through the interface and through the parent, whose
// erased member reaches the lambda by a bridge.
// FILE: interfaces.kt

interface Parent<T> {
    fun apply(x: T): T
}

fun interface Child : Parent<Int> {
    override fun apply(x: Int): Int
}

// FILE: box.kt

fun box(): String {
    val child = Child { it + 1 }
    if (child.apply(1) != 2) return "Fail child: ${child.apply(1)}"
    val parent: Parent<Int> = child
    if (parent.apply(2) != 3) return "Fail parent: ${parent.apply(2)}"
    return "OK"
}
