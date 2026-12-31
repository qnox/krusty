// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: kotlinc-native rejects `@` in a declaration name.

// A top-level class whose name holds `@` is no local class: each member numbers its own lambdas.
inline fun <T> r(noinline f: () -> T): T = f()

class `a@b`(val p: Int) {
    fun a(): Int = r { p }

    fun b(): Int = r { p + 1 }

    val c: Int = r { p }
}

fun box(): String {
    val at = `a@b`(1)
    return if (at.a() + at.b() + at.c == 4) "OK" else "fail"
}
