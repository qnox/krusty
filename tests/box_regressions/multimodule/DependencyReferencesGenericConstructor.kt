// A library member passes a reference to a generic class's constructor as an initializer (ktor's
// `PluginBuilder.onCall` passes `::OnCallContext`, a `KFunction2<PluginConfig, PipelineContext, OnCallContext<PluginConfig>>`).
// On Native and Wasm the body is lowered from the library's KLIB, where the reference is a rich
// reference whose wrapper constructs the class at the enclosing class's type argument.
// MODULE: lib
open class Base<C>(val config: C)

class CallContext<C>(config: C, val call: String) : Base<C>(config)

class Builder<C>(private val config: C) {
    val log = ArrayList<String>()

    private fun <X : Base<C>> register(name: String, init: (C, String) -> X, block: X.(String) -> Unit) {
        val context = init(config, name)
        context.block(name)
        log.add(name + ":" + context.config)
    }

    fun onCall(block: CallContext<C>.(String) -> Unit) {
        register("onCall", ::CallContext) { call -> block(call) }
    }
}

// MODULE: main(lib)
fun box(): String {
    val seen = ArrayList<String>()
    val builder = Builder("cfg")
    builder.onCall { call -> seen.add(this.call + "/" + call) }
    val result = builder.log.joinToString() + " " + seen.joinToString()
    return if (result == "onCall:cfg onCall/onCall") "OK" else result
}
