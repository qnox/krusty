// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the inherited statics are declared by a Java class.

// FILE: Base.java
public class Base {
    protected static String hidden() { return "O"; }
    public static String open() { return "K"; }
}

// FILE: box.kt
class Holder {
    fun hidden() = 1
    fun open() = 2

    inner class Inner : Base() {
        fun read(): String = hidden() + open()
    }

    class Nested : Base() {
        fun read(): String = hidden() + open()
    }
}

fun Holder.local(): String = object : Base() {
    fun read(): String = hidden() + open()
}.read()

fun box(): String {
    val holder = Holder()
    val inner = holder.Inner().read()
    if (inner != "OK") return "inner: $inner"
    val nested = Holder.Nested().read()
    if (nested != "OK") return "nested: $nested"
    return holder.local()
}
