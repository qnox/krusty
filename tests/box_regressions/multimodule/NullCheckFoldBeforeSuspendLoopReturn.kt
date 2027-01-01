// A suspend function returns the first non-null suspending result found in a loop: kotlinc folds
// the null check into `dup; ifnull ...; pop` although a `return` stands in front of the target,
// which continues the loop.
// MODULE: lib
interface Site {
    suspend fun claim(): String?
}

class Fixed(private val answer: String?) : Site {
    override suspend fun claim(): String? = answer
}

// MODULE: main(lib)
import kotlin.coroutines.*

suspend fun firstClaim(sites: List<Site>): String {
    for (site in sites) {
        val claimed = site.claim()
        if (claimed != null) return claimed
    }
    throw IllegalStateException("no site")
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val found = run { firstClaim(listOf(Fixed(null), Fixed("second"), Fixed("third"))) }
    val none = try {
        run { firstClaim(listOf(Fixed(null))) }
    } catch (e: IllegalStateException) {
        e.message
    }
    return if (found == "second" && none == "no site") "OK" else "$found $none"
}
