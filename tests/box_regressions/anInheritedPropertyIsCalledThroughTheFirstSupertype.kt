// WITH_STDLIB
interface N {
    val v: String
}

interface W {
    val v: Any
}

interface M {
    val v: CharSequence
}

interface VW : W

interface VN : N

open class KN {
    val v: String = "k"
}

abstract class A : W, N

abstract class B : N, W

abstract class D : VW, N

abstract class E : M, W, N

abstract class F : W, KN()

abstract class H : VN, W

interface I : W, N

abstract class J : I, M

class Value : A(), I {
    override val v = "ab"
}

class Other : B() {
    override val v = "abc"
}

class Third : D() {
    override val v = "a"
}

class Fourth : E() {
    override val v = "a"
}

class Fifth : F()

class Sixth : H() {
    override val v = "a"
}

class Seventh : J() {
    override val v = "a"
}

fun a(x: A) = x.v.length
fun b(x: B) = x.v.length
fun d(x: D) = x.v.length
fun e(x: E) = x.v.length
fun f(x: F) = x.v.length
fun h(x: H) = x.v.length
fun i(x: I) = x.v.length
fun j(x: J) = x.v.length
fun inside(x: A) = with(x) { v.length }

fun k(x: A) = x.extension()

fun A.extension() = v.length

fun c(x: A) = x::v.get().length

fun unbound(x: A) = (A::v)(x).length

fun mapped(x: A) = listOf(x).map(A::v).first().length

fun box(): String {
    val lengths =
        listOf(
            a(Value()),
            b(Other()),
            d(Third()),
            e(Fourth()),
            f(Fifth()),
            h(Sixth()),
            i(Value()),
            j(Seventh()),
            inside(Value()),
            k(Value()),
            c(Value()),
            unbound(Value()),
            mapped(Value()),
        )
    return if (lengths == listOf(2, 3, 1, 1, 1, 1, 2, 1, 2, 2, 2, 2, 2)) "OK" else lengths.toString()
}
