// LANGUAGE: +ContextParameters
class Slot<V>(val value: V)

fun Slot<String>.run(): String {
    context(s: Slot<T>)
    fun <T> pick(): Slot<T> = s
    return pick().value
}

fun box(): String = Slot("OK").run()
