// An unqualified call walks the implicit receivers nearest first, and on each one takes a member,
// then a local extension, then the receiver's other extensions.

class A {
    fun m(r: (String) -> String): String = "A.member " + r("x")
    fun num(n: Int): String = "A.member $n"
    fun p1(): String {
        fun A.m(r: (String) -> String): String = "local " + r("x")
        return m { it }
    }
    fun p1n(): String {
        fun A.num(n: Int): String = "local $n"
        return num(1)
    }
}
class Outer {
    fun pick(r: (String) -> String): String = "outer member " + r("x")
    fun num(n: Int): String = "outer member $n"
    inner class In {
        fun p2(): String {
            fun Outer.pick(r: (String) -> String): String = "local " + r("x")
            return pick { it }
        }
        fun p9(): String {
            fun In.pick(r: (String) -> String): String = "local-In " + r("x")
            return pick { it }
        }
        fun p9n(): String {
            fun In.num(n: Int): String = "local-In $n"
            return num(1)
        }
    }
}
class B { fun only(n: Int) = "B.member $n" }
class C
fun C.top(n: Int) = "top-C $n"
fun p3(b: B, c: C): String = with(b) { with(c) {
    fun B.top(n: Int) = "local-B $n"
    top(1)
} }
fun p4(b: B, c: C): String = with(c) { with(b) {
    fun C.only(n: Int) = "local-C $n"
    only(1)
} }
fun p5(b: B, c: C): String {
    fun B.f(n: Int) = "local-B(outer block) $n"
    return with(b) { with(c) {
        run {
            fun C.f(n: Int) = "local-C $n"
            f(1)
        }
    } }
}
fun p6(b: B, c: C): String = with(b) { with(c) {
    fun C.g(n: Int) = "local-C(outer block) $n"
    run {
        fun B.g(n: Int) = "local-B(inner block) $n"
        g(1)
    }
} }
class D {
    fun C.ext(n: Int) = "memberExt-D $n"
    fun p11(b: B): String = with(b) { with(C()) {
        fun B.ext(n: Int) = "local-B $n"
        ext(1)
    } }
}
fun p10(a: A): String = with(a) {
    fun A.num(s: String) = "local string $s"
    num("s")
}
fun p12(a: A): String {
    fun label(n: Int) = "plain $n"
    return with(a) {
        run {
            fun A.label(n: Int) = "local extension $n"
            label(1)
        }
    }
}
fun A.p13(): String {
    fun pick(n: Int) = "enclosing function $n"
    if (n() > 0) {
        fun A.pick(n: Int) = "inner extension $n"
        return pick(1)
    }
    return "unreachable"
}
fun A.n() = 1
fun box(): String {
    val actual = listOf(
        A().p1(), A().p1n(), Outer().In().p2(), Outer().In().p9(), Outer().In().p9n(),
        p3(B(), C()), p4(B(), C()), p5(B(), C()), p6(B(), C()), D().p11(B()), p10(A()), p12(A()),
        A().p13(),
    )
    val expected = listOf(
        "A.member x", "A.member 1", "outer member x", "local-In x", "local-In 1",
        "top-C 1", "B.member 1", "local-C 1", "local-C(outer block) 1", "memberExt-D 1",
        "local string s", "plain 1", "enclosing function 1",
    )
    return if (actual == expected) "OK" else actual.toString()
}
