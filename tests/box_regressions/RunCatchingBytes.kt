sealed class Outcome {
    class Success : Outcome()
    class Failed(val message: String) : Outcome()
}

fun work(s: String) {
    if (s.isEmpty()) throw IllegalStateException("empty")
}

fun plain(s: String): Result<Unit> = runCatching { work(s) }

fun folded(s: String): Outcome = runCatching { work(s) }.fold(
    onSuccess = { Outcome.Success() },
    onFailure = { e -> Outcome.Failed(e.message ?: e.toString()) },
)

fun stored(s: String): Int {
    val result = runCatching { work(s) }
    println(s)
    return result.hashCode()
}

class Holder {
    fun member(s: String): Result<Unit> {
        val result = runCatching { work(s) }
        return result
    }
}

fun box(): String {
    if (!plain("a").isSuccess) return "fail plain success"
    if (plain("").exceptionOrNull()?.message != "empty") return "fail plain failure"
    if (folded("a") !is Outcome.Success) return "fail folded success"
    val failed = folded("")
    if (failed !is Outcome.Failed || failed.message != "empty") return "fail folded failure"
    if (stored("a") != Result.success(Unit).hashCode()) return "fail stored success"
    if (stored("") == Result.success(Unit).hashCode()) return "fail stored failure"
    if (!Holder().member("a").isSuccess) return "fail member success"
    if (Holder().member("").exceptionOrNull()?.message != "empty") return "fail member failure"
    return "OK"
}
