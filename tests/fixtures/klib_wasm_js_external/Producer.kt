package fixture.host

external interface BrowserBeacon {
    fun record(message: String): Int
}

external val browserBeacon: BrowserBeacon

fun send(): Int = browserBeacon.record("beacon")
