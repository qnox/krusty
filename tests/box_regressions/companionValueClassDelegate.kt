// WITH_STDLIB
// WORKS_WHEN_VALUE_CLASS
// A companion's delegate that is a value class is stored on the holder class, like any other
// companion delegate.
import kotlin.reflect.KProperty

var stored = "K"

OPTIONAL_JVM_INLINE_ANNOTATION
value class Named(val name: String) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = name + property.name

    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: String) {
        stored = name + value
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Maybe(val value: String?) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = value ?: property.name
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val count: Long) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): Long = count
}

class Holder {
    companion object {
        var named by Named("O")
        val maybe by Maybe(null)
        private val count by Count(2L)

        fun total(): Long = count
    }
}

fun box(): String {
    if (Holder.named != "Onamed") return "named: ${Holder.named}"
    Holder.named = "K"
    if (stored != "OK") return "stored: $stored"
    if (Holder.maybe != "maybe") return "maybe: ${Holder.maybe}"
    if (Holder.total() != 2L) return "total: ${Holder.total()}"
    return "OK"
}
