interface IFoo {
    fun foo(): String
}

interface Boxed {
    fun tag(): String
}

open class Base {
    open fun foo(): String = "B"
}

class Sub : Base() {
    override fun foo(): String = "OK"
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val x: Int) : Boxed {
    override fun tag(): String = "V:$x"
}

fun makeSub(): Sub = Sub()
fun makeInt(): Int = 42
fun makeV(x: Int): V = V(x)
fun takeNullable(x: Int?): Int = x ?: 0

tailrec fun defaultAnon(
    fake: Int,
    x: IFoo = object : IFoo {
        override fun foo(): String = "OK"
    }
): String = if (fake == 0) defaultAnon(1) else x.foo()

tailrec fun explicitAnon(fake: Int, x: IFoo): String =
    if (fake == 0) explicitAnon(1, object : IFoo { override fun foo() = "OK" }) else x.foo()

tailrec fun defaultSub(fake: Int, x: Base = Sub()): String =
    if (fake == 0) defaultSub(1) else x.foo()

tailrec fun explicitSub(fake: Int, x: Base): String =
    if (fake == 0) explicitSub(1, makeSub()) else x.foo()

tailrec fun defaultPrimitiveAny(fake: Int, x: Any = fake + 1): Any =
    if (fake == 0) defaultPrimitiveAny(1) else x

tailrec fun explicitPrimitiveAny(fake: Int, x: Any): Any =
    if (fake == 0) explicitPrimitiveAny(1, fake + 2) else x

tailrec fun defaultBoxed(fake: Int, x: Int? = fake + 1): Int =
    if (fake == 0) defaultBoxed(1) else x!!

tailrec fun explicitBoxed(fake: Int, x: Int?): Int =
    if (fake == 0) explicitBoxed(1, makeInt()) else x!!

tailrec fun chainedSub(
    fake: Int,
    a: IFoo = object : IFoo {
        override fun foo(): String = "OK"
    },
    b: String = a.foo()
): String = if (fake == 0) chainedSub(1) else b

tailrec fun chainedNullableCall(
    fake: Int,
    a: Int? = fake + 1,
    b: Int = takeNullable(a)
): Int = if (fake == 0) chainedNullableCall(1) else b

tailrec fun defaultValClassAny(fake: Int, v: Any = V(fake + 1)): Any =
    if (fake == 0) defaultValClassAny(1) else v

tailrec fun defaultValClassSupertype(fake: Int, v: Boxed = V(fake + 1)): String =
    if (fake == 0) defaultValClassSupertype(1) else v.tag()

tailrec fun defaultValClassNullable(fake: Int, v: V? = V(fake + 1)): Int =
    if (fake == 0) defaultValClassNullable(1) else v!!.x

tailrec fun explicitValClassNullable(fake: Int, v: V?): Int =
    if (fake == 0) explicitValClassNullable(1, makeV(42)) else v!!.x

tailrec fun narrowedArg(fake: Int, a: Any, s: String): String {
    if (fake == 0 && a is String) {
        return narrowedArg(1, "next", a)
    }
    return s
}

private object SubWrapper : IFoo {
    override fun foo(): String = "W"
}

fun box(): String {
    val a1 = defaultAnon(0)
    if (a1 != "OK") return "fail:defaultAnon:$a1"
    val a2 = explicitAnon(0, SubWrapper)
    if (a2 != "OK") return "fail:explicitAnon:$a2"
    val s1 = defaultSub(0)
    if (s1 != "OK") return "fail:defaultSub:$s1"
    val s2 = explicitSub(0, Sub())
    if (s2 != "OK") return "fail:explicitSub:$s2"
    val p1 = defaultPrimitiveAny(0)
    if (p1 != 2) return "fail:defaultPrimitiveAny:$p1"
    val p2 = explicitPrimitiveAny(0, 99)
    if (p2 != 2) return "fail:explicitPrimitiveAny:$p2"
    val b1 = defaultBoxed(0)
    if (b1 != 2) return "fail:defaultBoxed:$b1"
    val b2 = explicitBoxed(0, 1)
    if (b2 != 42) return "fail:explicitBoxed:$b2"
    val c1 = chainedSub(0)
    if (c1 != "OK") return "fail:chainedSub:$c1"
    val c2 = chainedNullableCall(0)
    if (c2 != 2) return "fail:chainedNullableCall:$c2"
    val v1 = defaultValClassAny(0)
    if (v1 != V(2)) return "fail:defaultValClassAny:$v1"
    val v2 = defaultValClassSupertype(0)
    if (v2 != "V:2") return "fail:defaultValClassSupertype:$v2"
    val v3 = defaultValClassNullable(0)
    if (v3 != 2) return "fail:defaultValClassNullable:$v3"
    val v4 = explicitValClassNullable(0, null)
    if (v4 != 42) return "fail:explicitValClassNullable:$v4"
    val n = narrowedArg(0, "OK", "")
    if (n != "OK") return "fail:narrowedArg:$n"
    return "OK"
}
