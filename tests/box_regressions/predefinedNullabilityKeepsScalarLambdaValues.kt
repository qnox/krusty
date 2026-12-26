// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the predefined JDK nullability enhances Java classes that only the JVM reference
// compiler can resolve.
import java.util.concurrent.ConcurrentHashMap

fun box(): String {
    val longs = ConcurrentHashMap<String, Long>()
    val first = longs.computeIfAbsent("seven") { it.length.toLong() * 2 }
    val second = longs.computeIfAbsent("seven") { 0L }
    val flags = ConcurrentHashMap<String, Boolean>()
    val empty = flags.computeIfAbsent("x") { it.isEmpty() }
    val lengths = ConcurrentHashMap<String, Int>()
    val length = lengths.computeIfAbsent("abc") { it.length }
    return if (first == 10L && second == 10L && !empty && length == 3) "OK" else "Fail"
}
