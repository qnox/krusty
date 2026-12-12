@file:OptIn(ExperimentalWasmJsInterop::class)

private class Payload(val token: String)

private fun <T : Any> roundTrip(value: T): T {
    val reference: JsAny = value.toJsReference()
    return reference.unsafeCast<JsReference<T>>().get()
}

fun box(): String {
    val payload = Payload("OK")
    if (payload.toJsReference() !== payload.toJsReference()) return "reference identity"
    if (roundTrip(payload) !== payload) return "object identity"
    if (roundTrip(513) != 513) return "boxed integer"
    if (roundTrip("reference") != "reference") return "string"
    return payload.token
}
