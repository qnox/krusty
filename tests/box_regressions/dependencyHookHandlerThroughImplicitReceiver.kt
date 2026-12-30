// MODULE: lib
// FILE: Hooks.kt
interface Hook<H> { fun install(h: H) }
class Call(val request: String)
object OnCall : Hook<(Call) -> Unit> {
    override fun install(h: (Call) -> Unit) { h(Call("a")) }
}
object OnCallAt : Hook<(Call, Int) -> Unit> {
    override fun install(h: (Call, Int) -> Unit) { h(Call("b"), 1) }
}
class Plugin {
    var seen = ""
    fun <H> on(hook: Hook<H>, handler: H) { hook.install(handler) }
}

// MODULE: box(lib)
// FILE: box.kt
// The dependency object's supertype fixes the handler type, so the lambda's last
// expression is discarded rather than becoming the handler's result.
fun Plugin.install() {
    on(OnCall) { call -> seen += call.request; call.request }
    on(OnCallAt) { call, at -> seen += call.request + at; at }
    on(OnCall) { seen += it.request; it }
}

fun box(): String {
    val plugin = Plugin()
    plugin.install()
    with(plugin) { on(OnCall) { call -> seen += "w"; call } }
    return if (plugin.seen == "ab1aw") "OK" else plugin.seen
}
