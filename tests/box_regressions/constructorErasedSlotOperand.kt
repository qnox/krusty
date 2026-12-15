class Holder<T>(val value: T)

class Narrow(val text: String)

fun <T> id(x: T): T = x

fun check(condition: Boolean, message: () -> String) {
    if (!condition) throw AssertionError(message())
}

inline fun <T> makeHolder(crossinline f: () -> T): Holder<T> = Holder(f())

inline fun makeFromLocal(x: Any): Holder<Any> = Holder(x)

fun box(): String {
    check(true) { "ok" }
    val caught = try {
        check(false) { "boom" }
        false
    } catch (e: AssertionError) {
        e.message == "boom"
    }
    if (!caught) return "fail-check"

    val msg: () -> String = { "hello" }
    if (Holder(msg()).value != "hello") return "fail-lambda"
    if (Holder(id("world")).value != "world") return "fail-id"

    val ints: Array<Int> = arrayOf(42)
    if (Holder(ints[0]).value != 42) return "fail-array"

    if (Holder(id(7)).value != 7) return "fail-id-int"

    if (Narrow(msg()).text != "hello") return "fail-narrow"
    if (makeHolder { "inline" }.value != "inline") return "fail-inline"
    if (makeFromLocal("local").value != "local") return "fail-local"
    return "OK"
}
