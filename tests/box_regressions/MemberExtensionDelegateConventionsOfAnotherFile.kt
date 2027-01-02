// WITH_STDLIB

// FILE: owner.kt
import kotlin.reflect.KProperty

class Held<T>(val value: T)

open class Store {
    private var log = ""

    operator fun <T> Held<T>.provideDelegate(thisRef: Any?, property: KProperty<*>): Held<T> {
        log += property.name + ";"
        return this
    }

    operator fun <T> Held<T>.getValue(thisRef: Any?, property: KProperty<*>): T = value

    operator fun Int.getValue(thisRef: Any?, property: KProperty<*>): String = property.name + this

    operator fun Int.setValue(thisRef: Any?, property: KProperty<*>, value: String) {
        log += property.name + "=" + value + ";"
    }

    fun seen(): String = log
}

// FILE: use.kt
class Settings : Store() {
    val prefix: String by Held("/")
    var count: String by 7
}

fun box(): String {
    val settings = Settings()
    if (settings.prefix != "/") return "prefix: " + settings.prefix
    if (settings.count != "count7") return "count: " + settings.count
    settings.count = "two"
    return if (settings.seen() == "prefix;count=two;") "OK" else settings.seen()
}
