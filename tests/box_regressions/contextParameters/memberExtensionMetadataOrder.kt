// LANGUAGE: +ContextParameters
// WITH_STDLIB

class Ctx(val tag: String)
class Recv(val label: String)

class Host {
    context(c: Ctx)
    fun Recv.named(): String = c.tag + label

    context(_: Ctx)
    fun Recv.anonymous(suffix: String): String = label + suffix

    context(c: Ctx)
    val Recv.namedProp: String
        get() = c.tag + label

    context(_: Ctx)
    val Recv.anonymousProp: String
        get() = label
}

fun box(): String {
    val host = Host()
    val recv = Recv("K")
    return with(Ctx("O")) {
        with(host) {
            if (recv.named() != "OK") return "fail named"
            if (recv.anonymous("!") != "K!") return "fail anonymous"
            if (recv.namedProp != "OK") return "fail namedProp"
            if (recv.anonymousProp != "K") return "fail anonymousProp"
            "OK"
        }
    }
}
