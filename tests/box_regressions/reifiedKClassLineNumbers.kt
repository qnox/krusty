import kotlin.reflect.KClass

var recorded: KClass<*>? = null
private var privateRecorded: KClass<*>? = null
lateinit var lateRecorded: KClass<*>

inline fun <reified T : Any> recordReified(): T? {
    recorded = T::class
    return null
}

inline fun <reified T> reifiedSimpleName(x: T) = T::class.simpleName

class Writer {
    fun writeAll() {
        recorded = String::class
        privateRecorded = String::class
        lateRecorded = String::class
        recorded =
            Int::class
    }
}

fun writeFromFacade() {
    recorded =
        String::class
    lateRecorded =
        String::class
}

fun box(): String {
    val dropped: String? = recordReified()
    if (dropped != null) return "fail-dropped"
    if (recorded?.simpleName != "String") return "fail-recorded:${recorded?.simpleName}"

    val name = reifiedSimpleName("hello")
    if (name != "String") return "fail-name:$name"

    Writer().writeAll()
    if (recorded?.simpleName != "Int") return "fail-writer-rec:${recorded?.simpleName}"
    if (privateRecorded?.simpleName != "String") return "fail-writer-priv:${privateRecorded?.simpleName}"
    if (lateRecorded.simpleName != "String") return "fail-writer-late:${lateRecorded.simpleName}"

    writeFromFacade()
    if (recorded?.simpleName != "String") return "fail-facade-rec:${recorded?.simpleName}"
    if (lateRecorded.simpleName != "String") return "fail-facade-late:${lateRecorded.simpleName}"

    return "OK"
}
