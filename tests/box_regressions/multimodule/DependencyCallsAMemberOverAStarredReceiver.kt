// A library body calls a member returning `MutableList<suspend Context<S>.(S) -> Unit>` on a
// `Pipeline<*>` (ktor's `Pipeline.interceptors`): the producer serializes the function argument with
// the star-reached parameters approximated. On Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
class Context<S>(val subject: S)

class Pipeline<S : Any> {
    private val interceptors = mutableListOf<suspend Context<S>.(S) -> Unit>()

    fun intercept(block: suspend Context<S>.(S) -> Unit) {
        interceptors.add(block)
    }

    fun interceptors(): MutableList<suspend Context<S>.(S) -> Unit> = interceptors
}

fun interceptorCount(pipeline: Pipeline<*>): Int = pipeline.interceptors().size

// MODULE: main(lib)
fun box(): String {
    val pipeline = Pipeline<String>()
    pipeline.intercept { }
    pipeline.intercept { }
    return if (interceptorCount(pipeline) == 2) "OK" else "fail"
}
