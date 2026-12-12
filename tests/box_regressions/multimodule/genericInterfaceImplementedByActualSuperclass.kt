// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
interface Source<T> {
    fun next(): T
    val last: T
    fun feed(value: T): String
}

expect open class Counter() {
    fun next(): Int
    val last: Int
    fun feed(value: Int): String
}

class Child : Counter(), Source<Int>

fun drive(source: Source<Int>): String {
    val first = source.next()
    val second = source.next()
    return source.feed(first + second) + source.last
}

// MODULE: platform()()(common)
// FILE: Platform.kt
actual open class Counter {
    private var state = 0
    actual fun next(): Int = ++state
    actual val last: Int get() = state
    actual fun feed(value: Int): String = "sum$value-"
}

fun box(): String = if (drive(Child()) == "sum3-2") "OK" else "fail"
