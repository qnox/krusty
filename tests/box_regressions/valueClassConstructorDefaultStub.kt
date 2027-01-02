// A constructor's default-argument entry takes a defaulted value class over a nullable type as the
// box, in the file that declares it and in one that calls it.
// WITH_STDLIB
// FILE: base.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val n: String?)

class C(val n: N = N(null))

class D(val x: Int, val n: N = N("d")) {
    constructor(n: N = N("s"), tag: Char = 'c') : this(1, n)
}

open class O(val n: N = N("o"), val m: N = n, val e: N? = null)

class Local : O(N("l"))

class Plain : O()

class Delegating : O {
    constructor() : super()
}

class Chained(val v: N) {
    constructor(a: N = N("y"), b: N = a, c: Int = 0) : this(b)
}

class Outer {
    inner class In(val n: N = N("in"))
}

enum class E(val n: N = N("e")) { A, B(N("b")) }

// An entry with a body is a subclass, which calls the constructor itself.
enum class F(val b: N = N("f"), val c: Int = 0) {
    X,
    Z(c = 1) {
        override fun toString() = "zz"
    },
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: N)

// A secondary constructor that leaves out one value class before a supplied one of another.
class Sec(val r: String) {
    constructor(a: N = N("a"), b: S = S(N("q")), c: Int = 1) : this("${a.n}${b.s.n}$c")
}

fun base(value: O): O = value

fun secondary(): String = "${Sec(b = S(N("r"))).r} ${Sec(b = S(N(null)), c = 2).r} ${F.X.b.n} ${F.Z.b.n}"

fun here(): String =
    "${C().n} ${D(2).n} ${D().n} ${base(Local()).m} ${base(Plain()).m} ${base(Delegating()).m} ${Chained(a = N("z")).v} ${E.A.n} ${E.B.n}"

// FILE: main.kt
fun box(): String {
    val there = "${C().n} ${C(N("x")).n} ${D(3, N("y")).n} ${D(tag = 'q').n} " +
        "${Outer().In().n} ${Outer().In(N("k")).n}"
    val expected = "N(n=null) N(n=x) N(n=y) N(n=s) N(n=in) N(n=k)"
    if (there != expected) return "there: $there"
    val chosen = secondary()
    if (chosen != "ar1 anull2 f f") return "secondary: $chosen"
    val local = here()
    val expectedHere = "N(n=null) N(n=d) N(n=s) N(n=l) N(n=o) N(n=o) N(n=z) N(n=e) N(n=b)"
    return if (local == expectedHere) "OK" else "here: $local"
}
