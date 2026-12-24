// A property reference the program uses only as a function, beside a `toString` through an erased
// type: the Wasm backend must not decline the file for a function value it cannot print.

class A(val q: String)

fun <T> call(f: () -> T): T = f()
fun <T> render(value: T): String = "$value"

fun box(): String {
    val a = A("a")
    if (call(a::q) != "a") return "fail 1"
    if (call("OK"::length) != 2) return "fail 2"
    if (render(1) != "1") return "fail 3"
    return "OK"
}
