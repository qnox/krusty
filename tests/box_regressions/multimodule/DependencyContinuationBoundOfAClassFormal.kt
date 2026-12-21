// A library suspend member of a generic class whose type parameters are bounded by an interface and
// by that interface's nested class, as ktor's `EmbeddedServer.stop` and `destroy` are. The bodies
// are lowered from the library's KLIB on Native and Wasm, where each bound's class is read from
// the serialized declaration.
// MODULE: lib
import kotlin.coroutines.*

interface Engine {
    open class Configuration

    suspend fun halt()
}

class Server<TEngine : Engine, TConfiguration : Engine.Configuration>(
    val engine: TEngine,
    val configuration: TConfiguration,
) {
    private suspend fun destroy(code: Int) {
        engine.halt()
    }

    suspend fun stop(): Int {
        destroy(1)
        return 2
    }
}

class Impl : Engine {
    var halted = false

    override suspend fun halt() {
        halted = true
    }
}

fun stopped(): String {
    val impl = Impl()
    val server = Server(impl, Engine.Configuration())
    var code = 0
    val body: suspend () -> Unit = { code = server.stop() }
    body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
    return if (impl.halted && code == 2) "OK" else "halted=${impl.halted} code=$code"
}

// MODULE: main(lib)
fun box(): String = stopped()
