package fixture.host

external interface BrowserBeacon {
    fun record(message: String): Int
    fun byteCode(): Byte
}

external val browserBeacon: BrowserBeacon

fun send(): Int = browserBeacon.record("beacon")

external val exports: BrowserBeacon

fun sendFromExports(): Int = exports.record("second")

external val shortCode: Short

fun narrowNumbers(): Boolean =
    browserBeacon.byteCode().toInt() == -1 && shortCode.toInt() == -2
