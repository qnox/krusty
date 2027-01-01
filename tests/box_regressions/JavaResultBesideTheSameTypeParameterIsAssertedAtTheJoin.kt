// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: A Java generic result and the intrinsic call that asserts it are JVM declarations.

// FILE: Source.java
public class Source {
    private final Object value;

    public Source(Object value) {
        this.value = value;
    }

    public <T> T read(Class<T> type) {
        return type.cast(value);
    }
}

// FILE: main.kt
class Holder(private val source: Source) {
    fun <T : Any> ifElse(type: Class<T>, flag: Boolean, fallback: T): T {
        return if (flag) fallback else source.read(type)
    }

    fun <T : Any> reversed(type: Class<T>, flag: Boolean, fallback: T): T {
        return if (flag) source.read(type) else fallback
    }

    fun <T : Any> viaWhen(type: Class<T>, flag: Boolean, fallback: T): T {
        return when {
            flag -> fallback
            else -> source.read(type)
        }
    }
}

fun box(): String {
    val holder = Holder(Source("b"))
    if (holder.ifElse(String::class.java, false, "a") != "b") return "ifElse"
    if (holder.reversed(String::class.java, true, "a") != "b") return "reversed"
    if (holder.viaWhen(String::class.java, true, "a") != "a") return "viaWhen"
    return "OK"
}
