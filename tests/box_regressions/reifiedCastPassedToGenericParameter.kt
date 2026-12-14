// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `Intrinsics.reifiedOperationMarker` and its `checkcast` are JVM bytecode; the
// program pins that a cast passed straight to a generic parameter carries one marker, as in kotlinc.
fun <A> take(a: A): A = a

inline fun <reified T> pass(x: Any): T = take(x as T)

inline fun <reified T> passSafely(x: Any): T? = take(x as? T)

fun box(): String {
    if (pass<String>("O") != "O") return "fail pass"
    if (passSafely<String>(1) != null) return "fail safe"
    return pass<String>("K").let { "O" + it }.let { if (it == "OK") it else "fail $it" }
}
