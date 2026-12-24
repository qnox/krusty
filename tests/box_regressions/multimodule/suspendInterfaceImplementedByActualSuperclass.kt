// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

interface Source<T> {
    suspend fun next(): T
    suspend fun feed(value: T): String
}

expect open class Counter() {
    suspend fun next(): Int
    suspend fun feed(value: Int): String
}

class Child : Counter(), Source<Int>

suspend fun drive(source: Source<Int>): String {
    val first = source.next()
    val second = source.next()
    return source.feed(first + second)
}

fun run(start: suspend () -> String): String {
    var result = "unset"
    start.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return result
}

// MODULE: platform()()(common)
// FILE: Platform.kt
actual open class Counter {
    private var state = 0
    actual suspend fun next(): Int = ++state
    actual suspend fun feed(value: Int): String = "sum$value-$state"
}

fun box(): String = if (run { drive(Child()) } == "sum3-2") "OK" else "fail"
