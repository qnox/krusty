// A contract's non-null conclusion about an argument written as a safe-call chain proves every
// link of the chain, as `a?.b != null` does: `requireNotNull(send.file?.id)` leaves `send.file`
// non-null, whether the call is a statement or a local's initializer.

class Part(val id: String?, val name: String)

class Send(val file: Part?)

fun statement(send: Send): String {
    requireNotNull(send.file?.id)
    return send.file.name
}

fun initializer(send: Send): String {
    val id = requireNotNull(send.file?.id)
    return id + send.file.name
}

fun box(): String {
    if (statement(Send(Part("1", "a"))) != "a") return "fail: statement"
    if (initializer(Send(Part("1", "a"))) != "1a") return "fail: initializer"
    return "OK"
}
