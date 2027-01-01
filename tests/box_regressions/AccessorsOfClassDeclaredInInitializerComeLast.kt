import kotlin.coroutines.*

fun runIt(block: suspend () -> Unit) {
    block.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
}

interface Repo {
    suspend fun save(s: String): String
}

interface Engine {
    suspend fun plan(): String
}

class Service(val repo: Repo, val engine: Engine)

class Holder {
    private val saved = mutableListOf<String>()
    private val prefix = "p"
    val log = StringBuilder()

    private val repo = object : Repo {
        override suspend fun save(s: String): String {
            saved.add(prefix + s)
            return s
        }
    }

    private fun engine(plan: String = "d") = object : Engine {
        override suspend fun plan() = plan
    }

    private fun service(engine: Engine): Service = Service(repo, engine)

    fun first() = runIt {
        val service = service(engine())
        service.repo.save("a")
        log.append(service.engine.plan()).append(saved.size)
    }

    fun second() = runIt {
        val service = service(engine("x"))
        service.repo.save("b")
        log.append(service.engine.plan()).append(saved)
    }
}

fun box(): String {
    val holder = Holder()
    holder.first()
    holder.second()
    return if (holder.log.toString() == "d1x[pa, pb]") "OK" else holder.log.toString()
}
