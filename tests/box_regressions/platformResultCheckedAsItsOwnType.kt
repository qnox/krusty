// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: the value is a Java result, a platform type that kotlinc checks for null and
// then uses as the type the Java method declares.

// A Java result that is already a subtype of the declared type is checked as its own type: the
// widening to the declared type writes no cast, in a plain function and in a suspend one.
// FILE: Replies.java
public interface Replies<T> {
    T body();

    interface Mutable<T> extends Replies<T> {}

    static <T> Mutable<T> of(T value) {
        return () -> value;
    }
}

// FILE: test.kt
import kotlin.coroutines.startCoroutine

fun plain(x: String?): Replies<String> {
    if (x == null) return Replies.of("none")
    return Replies.of(x)
}

suspend fun suspending(x: String?): Replies<String> {
    val (first, second) = (if (x == null) null else Pair(x, x)) ?: return Replies.of("none")
    return Replies.of(first + second)
}

fun box(): String {
    if (plain(null).body() != "none") return "Fail: plain null"
    if (plain("a").body() != "a") return "Fail: plain"
    var result = "unset"
    val body: suspend () -> Unit = { result = suspending("b").body() }
    body.startCoroutine(kotlin.coroutines.Continuation(kotlin.coroutines.EmptyCoroutineContext) { })
    return if (result == "bb") "OK" else "Fail: suspend $result"
}
