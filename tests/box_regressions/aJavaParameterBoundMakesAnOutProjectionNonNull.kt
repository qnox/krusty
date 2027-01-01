// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: only a Java class's type parameter has a flexible upper bound.
import java.io.IOException

class Assert<out T>(val value: T)

fun <T> Assert<T>.isEqualTo(expected: T): Boolean = value == expected

fun readable(type: Class<out IOException?>): Class<out Throwable> = type

fun box(): String {
    val type: Class<out IOException?>? = IOException::class.java
    val thrown: Throwable = IOException()
    if (!Assert(thrown.javaClass).isEqualTo(type)) return "expected"
    return if (readable(IOException::class.java) == type) "OK" else "readable"
}
