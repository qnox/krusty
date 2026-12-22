// A dependency body that references a suspend member of an abstract class another library
// declares (`::proceed` handed to a `suspend () -> Unit`), where a class of that library overrides
// the member: the call runs the override on every lane. On Native and Wasm the body is lowered
// from the library's KLIB.
// MODULE: base
abstract class Ctx<T : Any, out C : Any>(val context: C) {
    abstract suspend fun proceed(): T
}

class Impl<C : Any>(context: C) : Ctx<Any, C>(context) {
    override suspend fun proceed(): Any = 1
}

fun <C : Any> impl(context: C): Ctx<Any, C> = Impl(context)

// MODULE: lib(base)
import kotlin.coroutines.*

class Pipeline {
    private var interceptor: (suspend Ctx<Any, String>.(Any) -> Unit)? = null

    fun intercept(block: suspend Ctx<Any, String>.(Any) -> Unit) {
        interceptor = block
    }

    fun execute(): Int {
        var result = 0
        val body: suspend () -> Unit = {
            impl("c").(interceptor!!)(5)
            result += 7
        }
        body.startCoroutine(Continuation(EmptyCoroutineContext) { })
        return result
    }
}

object Setup {
    fun install(pipeline: Pipeline, handler: suspend (String, suspend () -> Unit) -> Unit) {
        pipeline.intercept {
            handler(context, ::proceed)
        }
    }
}

fun run(): Int {
    val pipeline = Pipeline()
    Setup.install(pipeline) { _, proceed -> proceed() }
    return pipeline.execute()
}

// MODULE: main(lib, base)
fun box(): String {
    val result = run()
    return if (result == 7) "OK" else "FAIL $result"
}
