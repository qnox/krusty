// WITH_STDLIB
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine
import kotlin.coroutines.suspendCoroutine

private val events = mutableListOf<String>()
private var pending: Continuation<String>? = null

private fun record(tag: String): String {
    events.add(tag)
    return tag
}

private suspend fun step(label: String): String {
    events.add("enter:$label")
    val resumed = suspendCoroutine<String> { continuation ->
        pending = continuation
    }
    events.add("exit:$label:$resumed")
    return "$label($resumed)"
}

private suspend fun pickTransform(): suspend (String) -> String {
    val tag = step("pick")
    return { value -> step("$tag->$value") }
}

private suspend fun <T, R> drive(
    fetch: suspend (String) -> T,
    transform: suspend (T) -> R,
    combine: suspend (String, T) -> R,
    pick: suspend () -> suspend (T) -> R,
): String {
    val single = transform(fetch("a"))
    val paired = combine(record("first"), fetch("second"))
    val chosen = pick()(fetch("c"))
    return "$single|$paired|$chosen"
}

fun box(): String {
    events.clear()
    pending = null
    var result: String? = null
    val transform: suspend (String) -> String = { value -> step("t:$value") }
    val combine: suspend (String, String) -> String = { left, right ->
        step("$left+$right")
    }
    suspend {
        drive(::step, transform, combine, ::pickTransform)
    }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })

    val answers = listOf("1", "2", "3", "4", "5", "6", "7")
    var index = 0
    while (pending != null) {
        val current = pending!!
        pending = null
        val next = answers[index++]
        current.resume(next)
    }

    val expectedResult = "t:a(1)(2)|first+second(3)(4)|pick(5)->c(6)(7)"
    val expectedEvents = listOf(
        "enter:a",
        "exit:a:1",
        "enter:t:a(1)",
        "exit:t:a(1):2",
        "first",
        "enter:second",
        "exit:second:3",
        "enter:first+second(3)",
        "exit:first+second(3):4",
        "enter:pick",
        "exit:pick:5",
        "enter:c",
        "exit:c:6",
        "enter:pick(5)->c(6)",
        "exit:pick(5)->c(6):7",
    )
    return if (index == 7 && result == expectedResult && events == expectedEvents) {
        "OK"
    } else {
        "FAIL:$index:$result:$events"
    }
}
