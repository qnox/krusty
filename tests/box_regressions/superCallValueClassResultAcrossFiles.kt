// A `super` call into a class another file declares enters the value-class-mangled member.
// WITH_STDLIB
// FILE: base.kt
@file:Suppress("OPTIONAL_DECLARATION_USAGE_IN_NON_COMMON_SOURCE")

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val i: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class A(val any: Any)

open class Base {
    open fun g(): V = V("g")
    open fun take(v: V): String = v.s
    open fun n(): N = N(2)
    open fun a(): A = A("a")
    open fun maybe(): V? = V("m")
    internal open fun hidden(): V = V("h")
    open suspend fun later(): V = V("s")
    open fun plain(): String = "plain"
    @kotlin.jvm.JvmName("jn") fun jn0(v: String): String = v
}

// FILE: main.kt
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

class C : Base() {
    fun d(): String = super.g().s
    fun t(): String = super.take(V("t"))
    fun number(): Int = super.n().i
    fun any(): Any = super.a().any
    fun m(): V? = super.maybe()
    fun h(): String = super.hidden().s
    fun p(): String = super.plain()
    fun j(): String = super.jn0("jn")
    suspend fun s(): String = super.later().s
}

fun box(): String {
    val c = C()
    var later = ""
    suspend { later = c.s() }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    val got = "${c.d()} ${c.t()} ${c.number()} ${c.any()} ${c.m()?.s} ${c.h()} ${c.p()} ${c.j()} $later"
    return if (got == "g t 2 a m h plain jn s") "OK" else got
}
