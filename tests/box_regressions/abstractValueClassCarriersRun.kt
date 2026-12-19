OPTIONAL_JVM_INLINE_ANNOTATION
value class R<T>(val a: Any?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val a: String)

abstract class Receiver {
    abstract fun receive(r: R<Int>, k: Result<Int>, s: S, n: R<Int>?): String
    fun forward(r: R<Int>, k: Result<Int>, s: S, n: R<Int>?): String = receive(r, k, s, n)
}

interface Handler {
    fun handle(r: R<Int>, k: Result<Int>): String
}

class Impl : Receiver(), Handler {
    override fun receive(r: R<Int>, k: Result<Int>, s: S, n: R<Int>?): String = s.a
    override fun handle(r: R<Int>, k: Result<Int>): String = "K"
}

fun box(): String {
    val impl = Impl()
    return impl.forward(R(1), Result.success(2), S("O"), null) + impl.handle(R(3), Result.success(4))
}
