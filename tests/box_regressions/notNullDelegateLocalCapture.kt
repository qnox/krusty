// A local variable delegated to `Delegates.notNull` is captured by a lambda that an anonymous
// object holds. Reading it before it is assigned throws; afterwards the lambda sees the value.
import kotlin.properties.Delegates

fun box(): String {
    var answer by Delegates.notNull<String>()
    val reader = object {
        val read = { answer }
    }
    val early = try {
        reader.read()
    } catch (e: IllegalStateException) {
        "unset"
    }
    if (early != "unset") return "Fail: read before assignment gave $early"
    answer = "OK"
    return reader.read()
}
