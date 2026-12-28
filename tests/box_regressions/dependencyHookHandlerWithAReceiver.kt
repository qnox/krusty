// MODULE: lib
// FILE: Hooks.kt
interface Hook<H> { fun install(h: H) }
class Call(val request: String)
object OnCall : Hook<Call.() -> Unit> {
    override fun install(h: Call.() -> Unit) { Call("a").h() }
}
object OnCallAt : Hook<Call.(Int) -> Unit> {
    override fun install(h: Call.(Int) -> Unit) { Call("b").h(1) }
}
class Plugin {
    var seen = ""
    fun <H> on(hook: Hook<H>, handler: H) { hook.install(handler) }
}

// MODULE: box(lib)
// FILE: box.kt
// The dependency object's supertype makes the handler a function with a receiver, which the
// member's own parameter, a type variable, does not say.
fun box(): String {
    val plugin = Plugin()
    plugin.on(OnCall) { plugin.seen += request }
    plugin.on(OnCall) { val implicit: String = this.request; plugin.seen += implicit }
    plugin.on(OnCallAt) { at -> plugin.seen += request + at }
    return if (plugin.seen == "aab1") "OK" else plugin.seen
}
