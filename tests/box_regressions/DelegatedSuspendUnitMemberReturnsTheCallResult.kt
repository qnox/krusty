// WITH_STDLIB
import kotlin.coroutines.*

interface Session {
    suspend fun start()
    suspend fun count(): Int
    suspend fun name(): String
}

class Plain : Session {
    var started = false

    override suspend fun start() {
        started = true
    }

    override suspend fun count(): Int = 3

    override suspend fun name(): String = "n"
}

class Scoped(private val inner: Session) : Session by inner

// A written body that returns a `Unit` call keeps its coercion after the suspension check.
class Written(private val inner: Session) : Session {
    override suspend fun start() = inner.start()

    override suspend fun count(): Int = inner.count()

    override suspend fun name(): String = inner.name()
}

suspend fun run(session: Session): String {
    session.start()
    session.count()
    return session.name()
}

fun box(): String {
    val plain = Plain()
    var result = "unset"
    suspend { result = run(Scoped(plain)) + run(Written(plain)) }
        .startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (result == "nn" && plain.started) "OK" else "Fail: $result"
}
