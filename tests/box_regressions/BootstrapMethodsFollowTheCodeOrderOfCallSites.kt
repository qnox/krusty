// The lambda inside the outer call's lambda is compiled before the receiver chain that precedes it
// in the code, but kotlinc registers a call site's bootstrap entry when it writes the
// instruction: the table lists the success handler's call site first.
fun render(f: () -> Any?): String = f().toString()

fun handle(result: Result<Int>, log: MutableList<String>) {
    result.onSuccess { value ->
        log.add(render { "ok $value" })
    }.onFailure { error ->
        log.add(render { "failed ${error.message}" })
    }
}

fun box(): String {
    val log = mutableListOf<String>()
    handle(Result.success(3), log)
    handle(Result.failure(IllegalStateException("no")), log)
    return if (log == listOf("ok 3", "failed no")) "OK" else "Fail: $log"
}
