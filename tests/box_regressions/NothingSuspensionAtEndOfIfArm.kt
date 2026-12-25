import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

suspend fun fail(): Nothing = throw IllegalStateException("failed")

suspend fun guarded(fails: Boolean) {
    if (fails) {
        fail()
    }
}

suspend fun neverThenThrow(never: Boolean, thrown: Boolean) {
    if (never) {
        fail()
    }
    if (thrown) {
        throw IllegalArgumentException("thrown")
    }
}

suspend fun throwThenNever(thrown: Boolean, never: Boolean) {
    if (thrown) {
        throw IllegalArgumentException("thrown")
    }
    if (never) {
        fail()
    }
}

fun run(body: suspend () -> Unit): String? {
    var done = false
    var thrown: Throwable? = null
    body.startCoroutine(
        Continuation(EmptyCoroutineContext) {
            thrown = it.exceptionOrNull()
            done = true
        },
    )
    return if (done) thrown?.message ?: "none" else "suspended"
}

fun box(): String {
    val results = listOf(
        run { guarded(false) },
        run { guarded(true) },
        run { neverThenThrow(false, false) },
        run { neverThenThrow(true, false) },
        run { neverThenThrow(false, true) },
        run { throwThenNever(false, false) },
        run { throwThenNever(true, false) },
        run { throwThenNever(false, true) },
    )
    val expected = listOf("none", "failed", "none", "failed", "thrown", "none", "thrown", "failed")
    return if (results == expected) "OK" else "wrong: $results"
}
