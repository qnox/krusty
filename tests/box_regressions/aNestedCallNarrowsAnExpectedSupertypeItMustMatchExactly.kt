import java.util.stream.Collectors
import java.util.stream.Stream

class Col<T, R>(val make: (T) -> R)

class Src<T>(val v: T) {
    fun <R> collect(c: Col<in T, R>): R = c.make(v)
}

fun <T> wrap(): Col<T, List<T>> = Col { listOf(it) }

fun <A, R> feed(a: A, c: Col<in A, R>): R = c.make(a)

fun member(s: Src<String>): Collection<Any> = s.collect(wrap())

fun topLevel(): Collection<Any> = feed("x", wrap())

fun direct(s: Stream<String>): Collection<Any> = s.collect(Collectors.toList())

fun used(s: Stream<String>): Collection<Any> {
    return s.use { it.collect(Collectors.toList()) }
}

fun box(): String {
    val collected = listOf(
        member(Src("a")),
        topLevel(),
        direct(Stream.of("b")),
        used(Stream.of("c")),
    ).flatten()
    return if (collected == listOf("a", "x", "b", "c")) "OK" else "fail: $collected"
}
