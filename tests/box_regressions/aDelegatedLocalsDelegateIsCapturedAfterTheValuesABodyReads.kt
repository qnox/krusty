// A delegated local is read through its local accessor, so a lambda or local function takes the
// delegate after the values its own body reads.
import kotlin.reflect.KProperty

class Delegate(private val value: String) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>) = value
}

fun box(): String {
    val x by Delegate("x")
    class Local(val k: String) {
        fun a(): () -> String = { x + k }
    }
    fun f(s: String): () -> String = { x + s }
    val result = Local("k").a()() + f("s")()
    return if (result == "xkxs") "OK" else result
}
