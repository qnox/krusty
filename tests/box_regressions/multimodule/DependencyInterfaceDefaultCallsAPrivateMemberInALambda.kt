// A library interface's default member hands a lambda to a pipeline, and the lambda calls a
// private function and a private property getter of the interface: the member is the one the interface declares, whichever
// class installs it (a Ktor client engine's `install` does this with its private
// `checkExtensions`).
// MODULE: lib
class Pipeline {
    private val steps = ArrayList<() -> String>()

    fun intercept(step: () -> String) {
        steps.add(step)
    }

    fun run(): String = steps.joinToString(",") { it() }
}

interface Engine {
    val name: String

    private val closed: Boolean get() = name.isEmpty()

    private fun check(text: String): String = if (closed) "closed" else "$name:$text"

    fun install(pipeline: Pipeline) {
        pipeline.intercept { check("x") }
    }
}

abstract class EngineBase : Engine

class PipelineEngine : EngineBase() {
    override val name: String get() = "engine"
}

class Client(val engine: Engine) {
    val pipeline = Pipeline()

    init {
        engine.install(pipeline)
    }
}

// MODULE: main(lib)
fun box(): String {
    val result = Client(PipelineEngine()).pipeline.run()
    return if (result == "engine:x") "OK" else result
}
