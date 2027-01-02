// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: java.util.stream.Collector is invariant in its result and exists on the JVM only.
import java.util.stream.Collectors
import java.util.stream.Stream

fun direct(s: Stream<String>): Collection<Any> = s.collect(Collectors.toList())

fun anyStream(s: Stream<Any>): Collection<Any> = s.collect(Collectors.toList())

fun used(s: Stream<String>): Collection<Any> {
    return s.use { it.collect(Collectors.toList()) }
}

fun box(): String {
    val collected = listOf(direct(Stream.of("b")), used(Stream.of("c"))).flatten()
    if (collected != listOf("b", "c")) return "fail: $collected"
    val anyCollected = anyStream(listOf<Any>("a", "b").stream())
    return if (anyCollected.size == 2) "OK" else "fail any: $anyCollected"
}
