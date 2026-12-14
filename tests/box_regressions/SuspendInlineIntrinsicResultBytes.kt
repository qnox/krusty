// WITH_STDLIB
import kotlin.coroutines.*
import kotlin.coroutines.intrinsics.*

suspend inline fun <T> suspendWith(crossinline value: () -> T): T =
    suspendCoroutineUninterceptedOrReturn { continuation -> value() }

suspend fun tailText(): String = suspendWith { "a" }

suspend fun otherTailText(): String = suspendWith { "c" }

suspend fun tailNumber(): Int = suspendWith { 1 }

suspend fun otherTailNumber(): Int = suspendWith { 5 }

suspend fun storedNumber(): Int {
    val number = suspendWith { 2 }
    return number + 1
}

suspend fun otherStoredNumber(): Int {
    val number = suspendWith { 6 }
    return number + 1
}

suspend fun storedText(): String {
    val text = suspendWith { "b" }
    return text
}

suspend fun otherStoredText(): String {
    val text = suspendWith { "d" }
    return text
}

suspend fun all(): String {
    val first = tailText()
    val second = otherTailText()
    val third = storedText()
    val fourth = otherStoredText()
    val numbers = tailNumber() + otherTailNumber() + storedNumber() + otherStoredNumber()
    return first + second + third + fourth + numbers
}

fun box(): String {
    var result = ""
    ::all.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == "acbd16") "OK" else "Fail: $result"
}
