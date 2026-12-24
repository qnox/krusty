class FirstContext(val tag: String)
class SecondContext(val tag: String)

context(first: FirstContext)
fun needsFirst(): String = first.tag

context(second: SecondContext)
fun needsSecond(): String = second.tag

object Holder {
    fun viaObject(): String = with(FirstContext("K")) { needsFirst() }
}

fun box(): String {
    val outer = with(FirstContext("O")) { with(SecondContext("-")) { needsFirst() } }
    val inner = with(FirstContext("-")) { with(SecondContext("K")) { needsSecond() } }
    if (outer + inner != "OK") return "fail:$outer$inner"
    val objectScoped = with(SecondContext("-")) { Holder.viaObject() }
    return if (objectScoped == "K") "OK" else "fail object:$objectScoped"
}
