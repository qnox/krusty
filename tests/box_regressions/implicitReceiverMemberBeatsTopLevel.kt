// WITH_STDLIB
import kotlin.reflect.KProperty

class Builder {
    val log = StringBuilder()
    fun parameter(name: String) {
        log.append(name)
    }
}

class Named(private val suffix: String) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = property.name + suffix
}

abstract class Group {
    // A member of the implicit receiver: it wins over the top-level kotlin.error(Any).
    protected fun <T : Any> error(init: Builder.() -> Unit): Named {
        val builder = Builder()
        builder.init()
        return Named(builder.log.toString())
    }

    protected fun <T : Any> error(): Named = Named("")
}

object Diagnostics : Group() {
    val plain by error<String>()
    val withParameter by error<Int> { parameter("K") }
    val inferred = error<Long> { parameter("!") }
}

fun box(): String {
    if (Diagnostics.plain != "plain") return "fail: " + Diagnostics.plain
    if (Diagnostics.withParameter != "withParameterK") return "fail: " + Diagnostics.withParameter
    return "OK"
}
