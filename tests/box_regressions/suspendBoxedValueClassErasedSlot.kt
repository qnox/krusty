import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class IC(val x: Int)

suspend fun nullableIc(): IC? = IC(1)

suspend fun unboxedIc(ic: IC): IC = ic

suspend fun <T> genericSuspend(value: T): T = value

suspend fun useNullable(): Int = nullableIc()!!.x

suspend fun passToGeneric(): IC = genericSuspend(unboxedIc(IC(42)))

fun box(): String {
    var first = -1
    var second = -1
    val runFirst: suspend () -> Unit = {
        first = useNullable()
    }
    val runSecond: suspend () -> Unit = {
        second = passToGeneric().x
    }
    runFirst.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    runSecond.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (first == 1 && second == 42) "OK" else "fail: $first $second"
}
