// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxInt<T : Int>(val x: T?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxLong<T : Long>(val x: T?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxWrapper<T : BoxInt<Int>>(val x: T?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxIntersect<T>(val x: T?) where T : Int, T : Comparable<Int>

fun <T> boxGeneric(fn: () -> T): T = fn()

fun box(): String {
    val i1: BoxInt<Int> = boxGeneric { BoxInt(42) }
    val i2: BoxInt<Int> = BoxInt(null)
    if (i1.x != 42 || i2.x != null) return "fail Int"
    if (i1 == i2 || BoxInt<Int>(42) != i1) return "fail Int eq"
    if (i1.toString() != "BoxInt(x=42)" || i2.hashCode() != 0) return "fail Int any"

    val l1: BoxLong<Long> = boxGeneric { BoxLong(99L) }
    val l2: BoxLong<Long> = BoxLong(null)
    if (l1.x != 99L || l2.x != null || l1 == l2) return "fail Long"

    val w1: BoxWrapper<BoxInt<Int>> = boxGeneric { BoxWrapper(BoxInt(7)) }
    val w2: BoxWrapper<BoxInt<Int>> = BoxWrapper(null)
    if (w1.x?.x != 7 || w2.x != null || w1 == w2) return "fail Wrapper"

    val x1: BoxIntersect<Int> = boxGeneric { BoxIntersect(11) }
    val x2: BoxIntersect<Int> = BoxIntersect(null)
    if (x1.x != 11 || x2.x != null || x1 == x2) return "fail Intersect"

    return "OK"
}
