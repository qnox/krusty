// WITH_STDLIB
// A lambda's parameter and receiver come from a type parameter that another argument binds only
// through its supertype: an object or an instance of a subclass, passed to a top-level function,
// a member called on an explicit receiver, and a member called on an implicit one.

// FILE: hooks.kt
interface Hook<H> {
    fun install(handler: H)
}

object Send : Hook<Send.Sender.(Int) -> String> {
    class Sender {
        fun proceed(request: Int): String = "p$request"
    }

    override fun install(handler: Send.Sender.(Int) -> String) {
        seen += Sender().handler(1)
    }
}

class Length : Hook<(String) -> Int> {
    override fun install(handler: (String) -> Int) {
        seen += handler("abc")
    }
}

var seen = ""

fun <H> hook(hook: Hook<H>, handler: H) {
    hook.install(handler)
}

class Builder {
    fun <H> on(hook: Hook<H>, handler: H) {
        hook.install(handler)
    }
}

// A parameter inferred from its argument does not outrank another overload's declared one.
class Ranked {
    fun <T> pick(value: T, block: (T) -> Int): Int = -1
    fun pick(value: CharSequence, block: (Int) -> Int): Int = block(value.length)
}

// A spread argument of a vararg parameter binds its element type.
class Spread {
    fun <T> join(vararg values: T, extra: T, block: (T) -> Int): Int = block(extra) + values.size
}

fun plugin(body: Builder.() -> Unit) {
    Builder().body()
}

// FILE: main.kt
fun box(): String {
    hook(Send) { request -> proceed(request) }
    hook(Length()) { text -> text.length }
    Builder().on(Send) { request -> proceed(request + 1) }
    plugin {
        on(Send) { request -> proceed(request + 2) }
        on(Length()) { text -> text.length + 1 }
    }
    seen += Ranked().pick("text") { it + 1 }
    seen += Spread().join(*arrayOf("a"), extra = "bb") { it.length }
    with(Spread()) {
        seen += join(*arrayOf("c", "d"), extra = "eee") { it.length }
    }
    return if (seen == "p13p2p34535") "OK" else seen
}
