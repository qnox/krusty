class Dispatcher(val handler: (() -> Unit)?) {
    var calls = 0

    private fun invoke(action: () -> Unit) = action()

    fun dispatch(): Boolean {
        val callback = handler
        if (callback == null) return false
        invoke(callback)
        return true
    }

    fun dispatchProperty(): Boolean {
        if (handler == null) return false
        invoke(handler)
        return true
    }

    fun count() {
        calls++
    }
}

fun box(): String {
    val dispatcher = Dispatcher(null)
    if (dispatcher.dispatch() || dispatcher.dispatchProperty()) return "FAIL: null handler dispatched"
    lateinit var holder: Dispatcher
    holder = Dispatcher { holder.count() }
    if (!holder.dispatch() || !holder.dispatchProperty()) return "FAIL: handler not dispatched"
    return if (holder.calls == 2) "OK" else "FAIL: ${holder.calls}"
}
