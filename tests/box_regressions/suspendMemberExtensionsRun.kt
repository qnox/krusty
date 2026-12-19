import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class IC(val x: Int)

open class Base {
    open suspend fun IC.work(y: IC): Int = x + y.x
    open suspend fun String.label(y: IC): String = this + y.x
}

interface Api {
    suspend fun IC.twice(): Int = x * 2
}

class Impl : Base(), Api

fun box(): String {
    var result = ""
    suspend {
        with(Impl()) {
            result = "" + IC(1).work(IC(2)) + "k".label(IC(3)) + IC(4).twice()
        }
    }.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "3k38") "OK" else result
}
