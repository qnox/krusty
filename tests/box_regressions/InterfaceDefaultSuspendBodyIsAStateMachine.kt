// WITH_STDLIB
import kotlin.coroutines.*

interface Reader {
    suspend fun read(host: String): String?

    suspend fun readAll(host: String, attempts: Int = 3): String {
        var last: String? = null
        for (i in 1..attempts) {
            val r = read(host)
            if (r != null) return r
            last = "x$i"
        }
        return "failed $last"
    }
}

interface Base {
    suspend fun next(x: Int): Int = x + 1
}

interface Counter : Base {
    suspend fun total(x: Int, n: Int = 2): Int {
        var acc = super.next(x)
        for (i in 0 until n) {
            acc += next(i)
        }
        return acc
    }
}

class Flaky(private val succeedAt: Int) : Reader {
    private var calls = 0

    override suspend fun read(host: String): String? = if (++calls == succeedAt) "got $host" else null
}

object Plain : Counter

fun box(): String {
    var out = ""
    val body: suspend () -> Unit = {
        val first = Flaky(2).readAll("h")
        val second = Flaky(9).readAll("h", 2)
        val third = Plain.total(1)
        out = "$first/$second/$third"
    }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (out == "got h/failed x2/5") "OK" else out
}
