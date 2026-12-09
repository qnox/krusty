// Unqualified `this` in an anonymous object's superclass constructor is the enclosing instance.
open class Super(val host: Any)

class Host {
    fun create(): Super = object : Super(this) {}
}

fun box(): String {
    val host = Host()
    if (host.create().host !== host) return "fail"
    return "OK"
}
