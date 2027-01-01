// A suspend function returns a conditional over a null-checked local copy: the first branch is a
// generic suspend tail call, the else branch holds a try. kotlinc folds the check into
// `dup; ifnull ...; pop` although a try range starts at the null target.
// MODULE: lib
interface Slot<T> {
    suspend fun await(): T
}

class Filled<T>(private val value: T) : Slot<T> {
    override suspend fun await(): T = value
}

// MODULE: main(lib)
import kotlin.coroutines.*

class Cache {
    private val taken = HashMap<String, Any>()
    val failures = ArrayList<String>()

    suspend fun <T : Any> getOrCompute(key: String, compute: suspend () -> T): T {
        val winner = taken[key]
        return if (winner != null) {
            (winner as Slot<T>).await()
        } else {
            try {
                val value = compute()
                taken[key] = Filled(value)
                value
            } catch (e: IllegalStateException) {
                failures.add(key)
                throw e
            }
        }
    }
}

suspend fun fallback(): String = "f"

suspend fun asStatements(w: Slot<String>?): String {
    val s = w
    if (s != null) return s.await()
    try {
        return fallback()
    } catch (e: Exception) {
        return "e"
    }
}

suspend fun asExpression(w: Slot<String>?): String {
    val s = w
    return if (s != null) s.await() else try { fallback() } catch (e: Exception) { "e" }
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val cache = Cache()
    val first = run { cache.getOrCompute("k") { "computed" } }
    val second = run { cache.getOrCompute("k") { "again" } }
    val failed = try {
        run { cache.getOrCompute<String>("bad") { throw IllegalStateException("no") } }
    } catch (e: IllegalStateException) {
        e.message
    }
    val forms = "${run { asStatements(Filled("a")) }}${run { asStatements(null) }}" +
        "${run { asExpression(Filled("b")) }}${run { asExpression(null) }}"
    if (forms != "afbf") return forms
    return if (first == "computed" && second == "computed" && failed == "no" && cache.failures == listOf("bad")) "OK" else "$first $second $failed ${cache.failures}"
}
