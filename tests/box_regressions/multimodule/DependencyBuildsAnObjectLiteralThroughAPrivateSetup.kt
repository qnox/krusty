// A library's file-private factory builds an object literal extending a generic builder from its
// extension receiver's key and hands it to a file-private generic setup extension (ktor's
// `createPluginInstance` and `setupPlugin`). On Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
abstract class Builder<C>(val key: String) {
    abstract val application: String
    internal abstract val pipeline: String
    abstract val config: C
    val steps = ArrayList<String>()
}

class Instance(val builder: Builder<*>)

interface Plugin<P, C : Any, I> {
    val key: String
}

class Settings {
    var level = 0
}

private fun <C : Any, B : Builder<C>> B.setup(body: B.() -> Unit) {
    body()
}

private fun <P : String, C : Any> Plugin<P, C, Instance>.create(
    application: String,
    pipeline: P,
    body: Builder<C>.() -> Unit,
    createConfiguration: P.() -> C,
    configure: C.() -> Unit,
): Instance {
    val config = createConfiguration(pipeline).apply(configure)
    val current = this
    val builder = object : Builder<C>(current.key) {
        override val application: String = application
        override val pipeline: String = pipeline
        override val config: C = config
    }
    builder.setup(body)
    return Instance(builder)
}

fun <P : String, C : Any> Plugin<P, C, Instance>.install(
    application: String,
    pipeline: P,
    body: Builder<C>.() -> Unit,
    createConfiguration: P.() -> C,
    configure: C.() -> Unit,
): Instance = create(application, pipeline, body, createConfiguration, configure)

// MODULE: main(lib)
fun box(): String {
    val plugin = object : Plugin<String, Settings, Instance> {
        override val key = "plugin"
    }
    val instance = plugin.install(
        "app",
        "pipe",
        { steps.add(key + "/" + application + "/" + config.level) },
        { Settings() },
        { level = 4 },
    )
    val result = instance.builder.steps.joinToString()
    return if (result == "plugin/app/4") "OK" else result
}
