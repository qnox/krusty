// A branch of a `when` with an `else` arm joins its siblings' inference even as a statement: the
// first arm fixes `TV`, so the bare `Buildee()` arm is accepted. An inner class of a generic class
// has no type parameter of its own to infer.

class TargetType
class Buildee<TV> {
    fun setTypeVariable(value: TV) { storage = value }
    private var storage: TV = TargetType() as TV
}
fun <PTV> build(instructions: Buildee<PTV>.() -> Unit): Buildee<PTV> = Buildee<PTV>().apply(instructions)

class Outer<T>(val x: T) {
    inner class Inner(val y: Int) { val xx = x }
}

fun box(): String {
    if (true) build { setTypeVariable(TargetType()) } else Buildee()
    when ("") {
        "true" -> build { setTypeVariable(TargetType()) }
        "false" -> build {}
        else -> Buildee()
    }
    val inner = Outer(42).Inner(100)
    return if (inner.xx == 42 && inner.y == 100) "OK" else "FAIL"
}
