import kotlin.reflect.KProperty

val log = StringBuilder()

class Named {
    private var stored = ""

    operator fun getValue(thisRef: Any?, property: KProperty<*>) = property.name + stored

    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: String) {
        stored = value
    }
}

enum class En {
    E1 {
        val lazyValue by lazy {
            log.append("lazy;")
            "a"
        }
        val named: String by Named()
        var written: String by Named()

        override fun x(): String {
            written = "!"
            return lazyValue + lazyValue + named + written
        }
    },
    E2 {
        override fun x(): String {
            val local by lazy { "b" }
            val name by Named()
            return local + name
        }
    };

    abstract fun x(): String
}

fun box(): String {
    val first = En.E1.x()
    if (first != "aanamedwritten!") return first
    val second = En.E2.x()
    if (second != "bname") return second
    return if (log.toString() == "lazy;") "OK" else "log: $log"
}
