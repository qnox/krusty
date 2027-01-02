// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the arms call a generic JDK method, whose platform result is stored, null-checked and cast.

import java.util.Objects
import java.util.Optional
import java.util.function.Supplier

fun inBody(fail: Boolean): String {
    val s: String =
        try {
            Objects.requireNonNull(if (fail) throw IllegalStateException("x") else "body")
        } catch (e: Throwable) {
            Objects.requireNonNull("arm ${e.message}")
        }
    return s
}

fun inCatchOnly(fail: Boolean): String =
    try {
        if (fail) throw IllegalStateException("y")
        "plain"
    } catch (e: Throwable) {
        Objects.requireNonNull("arm ${e.message}")
    }

fun statement(): Int {
    var n = 0
    try {
        n += 1
    } catch (e: Throwable) {
        Objects.requireNonNull<Unit>(Unit)
    }
    return n
}

fun member(s: Supplier<String>): String = try { s.get() } catch (e: Exception) { "" }

fun opt(o: Optional<String>): String = try { o.get() } catch (e: Exception) { "" }

fun nested(s: Supplier<List<String>>): List<String> = try { s.get() } catch (e: Exception) { emptyList() }

class IntSupplier(private val fail: Boolean) : Supplier<Int> {
    override fun get(): Int = if (fail) throw RuntimeException() else 1
}

fun prim(s: Supplier<Int>): Int = try { s.get() } catch (e: Exception) { 2 }

fun box(): String {
    if (inBody(false) != "body") return "inBody"
    if (inBody(true) != "arm x") return "inBody catch"
    if (inCatchOnly(false) != "plain") return "inCatchOnly"
    if (inCatchOnly(true) != "arm y") return "inCatchOnly catch"
    if (statement() != 1) return "statement"
    if (member(Supplier { "ok" }) != "ok") return "member"
    if (member(Supplier { throw RuntimeException() }) != "") return "member catch"
    if (opt(Optional.of("opt")) != "opt") return "opt"
    if (opt(Optional.empty()) != "") return "opt catch"
    if (nested(Supplier { listOf("a") }) != listOf("a")) return "nested"
    if (nested(Supplier { throw RuntimeException() }).isNotEmpty()) return "nested catch"
    if (prim(IntSupplier(false)) != 1) return "prim"
    if (prim(IntSupplier(true)) != 2) return "prim catch"
    return "OK"
}
