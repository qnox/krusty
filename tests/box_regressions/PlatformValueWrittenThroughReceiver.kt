// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: the written value has a Java platform type, which only a Java declaration gives.
// FILE: Source.java
public class Source<T> {
    private final T value;

    public Source(T value) {
        this.value = value;
    }

    public T get() {
        return value;
    }
}

// FILE: main.kt
var top = ""

object Single { var v = "" }

class WithCompanion { companion object { var v = "" } }

open class Base { open var base = "" }

class Holder(var v: String) : Base() {
    var String.member: String
        get() = v
        set(value) {
            v = value
        }

    fun own(source: Source<String>) {
        this.v = source.get()
    }

    fun up(source: Source<String>) {
        super.base = source.get()
    }

    fun memberExtension(source: Source<String>) {
        "".member = source.get()
    }
}

var Holder.ext: String
    get() = v
    set(value) {
        v = value
    }

fun explicit(h: Holder, source: Source<String>) {
    h.v = source.get()
}

fun safe(h: Holder?, source: Source<String>) {
    h?.v = source.get()
}

fun extension(h: Holder, source: Source<String>) {
    h.ext = source.get()
}

fun safeExtension(h: Holder?, source: Source<String>) {
    h?.ext = source.get()
}

fun rejects(write: (Source<String>) -> Unit): Boolean =
    try {
        write(Source<String>(null))
        false
    } catch (e: NullPointerException) {
        true
    }

fun box(): String {
    val h = Holder("")
    val writes = listOf<(Source<String>) -> Unit>(
        { h.own(it) },
        { h.up(it) },
        { h.memberExtension(it) },
        { explicit(h, it) },
        { safe(h, it) },
        { extension(h, it) },
        { safeExtension(h, it) },
        { top = it.get() },
        { Single.v = it.get() },
        { WithCompanion.v = it.get() },
    )
    for ((index, write) in writes.withIndex()) {
        if (!rejects(write)) return "Fail: write $index took null"
    }
    for (write in writes) write(Source("OK"))
    return if (h.v == "OK" && h.base == "OK" && top == "OK") "OK" else "Fail: ${h.v} ${h.base} $top"
}
