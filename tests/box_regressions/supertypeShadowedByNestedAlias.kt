open class Base {
    fun ok(): String = "OK"
}

interface Marker {
    fun mark(): String = "marked"
}

class Shadowing : Base(), Marker {
    typealias Base = () -> Unit
    typealias Marker = (Int) -> Int
}

fun box(): String {
    val shadowing = Shadowing()
    if (shadowing.mark() != "marked") return "fail mark"
    return shadowing.ok()
}
