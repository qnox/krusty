// WITH_STDLIB
// A private member of an implicit receiver is not visible outside its class, so a call or a
// reference goes on to the farther receiver that has a member of the same name.

class Adapter {
    var log = ""

    private fun onEvent(event: String) {
        log += "A$event"
    }
}

class Relay {
    var log = ""

    private fun onEvent(event: String) {
        log += event
    }

    fun passed(): String {
        Adapter().run { listOf("a").forEach(::onEvent) }
        return log
    }

    fun typed(): String {
        Adapter().run {
            val handler: (String) -> Unit = ::onEvent
            handler("b")
        }
        return log
    }

    fun untyped(): String {
        Adapter().run {
            val handler = ::onEvent
            handler("c")
        }
        return log
    }

    fun called(): String {
        Adapter().run { onEvent("d") }
        return log
    }
}

fun box(): String {
    val relay = Relay()
    relay.passed()
    relay.typed()
    relay.untyped()
    val log = relay.called()
    return if (log == "abcd") "OK" else log
}
