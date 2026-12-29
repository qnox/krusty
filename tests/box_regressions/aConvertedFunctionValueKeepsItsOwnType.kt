// LANGUAGE: +UnitConversionsOnArbitraryExpressions
// WITH_STDLIB
import kotlin.reflect.KProperty0

fun interface KRunnable {
    fun run()
}

abstract class SubInt : () -> Int {
    override fun invoke(): Int {
        sideEffect += "O"
        return 42
    }
}

fun interface Fn<T> : (T) -> Unit {
    override fun invoke(x: T)
}

fun execute(r: KRunnable) {
    r.run()
}

var sideEffect = ""
val text: String = "p"

fun unit(f: () -> Unit) = f()

fun suspending(f: suspend (String) -> Unit) {}

fun property(p: KProperty0<String>) {
    execute(p)
}

fun smart(a: Any) {
    if (a is SubInt) execute(a)
}

fun generic(f: Fn<String>) {
    suspending(f)
}

fun <T : SubInt> bounded(t: T) {
    execute(t)
}

fun box(): String {
    val s = object : SubInt() {}
    execute(s)
    property(::text)
    smart(s)
    bounded(s)
    generic(object : Fn<String> { override fun invoke(x: String) {} })
    return if (sideEffect == "OOO") "OK" else sideEffect
}
