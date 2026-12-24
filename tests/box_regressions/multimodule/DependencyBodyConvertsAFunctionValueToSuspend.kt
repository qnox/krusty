// A library function receives a plain function value and hands it on where a suspend function of
// the same shape is expected: kotlinc wraps the value in a suspend conversion whose one bound value
// is the function value itself (a Ktor `embeddedServer` passes its `module` parameter this way).
// MODULE: lib
class Application(val name: String)

class Server(val application: Application, private val module: suspend Application.() -> String) {
    suspend fun start(): String = application.module()
}

fun embedded(name: String, module: Application.() -> String): Server =
    Server(Application(name), module)

// MODULE: main(lib)
import kotlin.coroutines.*

fun box(): String {
    var result = "not run"
    val server = embedded("app") { "$name:ready" }
    suspend { server.start() }.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    return if (result == "app:ready") "OK" else result
}
