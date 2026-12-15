// A function value's `invoke` takes every argument as `Object`, so the result of one `invoke`
// passed straight to another stays in its erased slot: kotlinc emits no `checkcast` between them.
fun twice(f: (String) -> String, s: String): String = f(f(s))
fun thrice(f: (String) -> String, s: String): String = f(f(f(s)))
fun pair(f: (String, String) -> String, a: String): String = f(f(a, a), f(a, a))

fun box(): String {
    if (twice({ it + "!" }, "x") != "x!!") return "fail twice"
    if (thrice({ it + "?" }, "y") != "y???") return "fail thrice"
    if (pair({ l, r -> l + r }, "o") != "oooo") return "fail pair"
    return "OK"
}
