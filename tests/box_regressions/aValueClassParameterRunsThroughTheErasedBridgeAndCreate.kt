import kotlin.coroutines.*
OPTIONAL_JVM_INLINE_ANNOTATION value class IC(val s: String)
OPTIONAL_JVM_INLINE_ANNOTATION value class BI(val v: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class G<T>(val t: T)
fun builder(c: suspend () -> Unit) {
    c.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}
fun box(): String {
    var res = ""
    val two: suspend (IC, IC) -> String = { a, b -> a.s + b.s }
    val receiver: suspend BI.() -> Unit = { res += v }
    val nullableReference: suspend (IC?) -> Unit = { res += it?.s }
    val nullableScalar: suspend (BI?) -> Unit = { res += it?.v }
    val generic: suspend (G<String>) -> Unit = { res += it.t }
    val unused: suspend (BI) -> Unit = { res += "u" }
    val nullableUnsigned: suspend (UInt?) -> Unit = { res += it }
    builder {
        res += two(IC("O"), IC("K"))
        BI(1).receiver()
        nullableReference(IC("r"))
        nullableReference(null)
        nullableScalar(BI(2))
        nullableScalar(null)
        generic(G("g"))
        unused(BI(3))
        nullableUnsigned(4u)
    }
    return if (res == "OK1rnull2nullgu4") "OK" else res
}
