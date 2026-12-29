// The left operand of `?:` is only one of the values the expression can have: it types what the
// fallback leaves open (a type argument, a literal, a lambda's parameters) and never rejects what
// the fallback produces, however the fallback is written.
fun <T> none(): List<T> = emptyList()

class Counter {
    var count = 0

    fun bump() {
        count++
    }
}

fun valueOrRun(text: String?, counter: Counter): Any {
    val value = text ?: run { counter.count++ }
    return value
}

fun list(values: List<String>?): Int {
    val value = values ?: none()
    return value.size
}

fun long(value: Long?): Long {
    val result = value ?: 3
    return result
}

fun length(function: ((String) -> Int)?): Int {
    val result = function ?: { it.length }
    return result("ab")
}

fun <T> id(value: T): T = value

fun lambdaArgument(function: ((String) -> Int)?): Int {
    val result = function ?: id { it.length }
    return result("abc")
}

fun branch(text: String?, run: Boolean, counter: Counter): Any {
    val value = text ?: if (run) counter.bump() else "x"
    return value
}

fun entry(text: String?, run: Boolean, counter: Counter): Any {
    val value = text ?: when {
        run -> counter.bump()
        else -> "x"
    }
    return value
}

fun branchRun(text: String?, flag: Boolean): Any {
    var count = 0
    val value = text ?: if (flag) run { count = 1 } else "x"
    return value
}

fun <T : Any> g(value: T?): T? = value

// Each nested fallback is checked once, so the depth costs nothing but its own size.
fun nested(a: String?): Any {
    var c = 0
    val x = g(a) ?: run {
        val y1 = g(a) ?: run {
            val y2 = g(a) ?: run {
                val y3 = g(a) ?: run {
                    val y4 = g(a) ?: run {
                        val y5 = g(a) ?: run {
                            val y6 = g(a) ?: run {
                                val y7 = g(a) ?: run {
                                    val y8 = g(a) ?: run {
                                        val y9 = g(a) ?: run {
                                            val y10 = g(a) ?: run {
                                                val y11 = g(a) ?: run {
                                                    val y12 = g(a) ?: run { c++ }
                                                    y12
                                                }
                                                y11
                                            }
                                            y10
                                        }
                                        y9
                                    }
                                    y8
                                }
                                y7
                            }
                            y6
                        }
                        y5
                    }
                    y4
                }
                y3
            }
            y2
        }
        y1
    }
    return x
}

fun produced(f: ((Int) -> Int)?): Int {
    val y = f ?: run { { it + 1 } }
    return y(1)
}

fun chained(s: String?, n: Int?): Any {
    val x = s ?: g(n) ?: run { 2.0 }
    return x
}

// A lower bound types a lambda's omitted parameters and never its result.
fun labelled(f: ((Int) -> Int)?): Int {
    val y = f ?: run { return@run { it + 2 } }
    return y(1)
}

fun direct(f: (() -> Int)?): Any {
    val y = f ?: { "s" }
    return y
}

fun box(): String {
    if (labelled(null) != 3) return "labelled"
    if ((direct(null) as () -> Any)() != "s") return "direct"
    if (produced(null) != 2 || produced({ it * 3 }) != 3) return "produced"
    if (chained("s", 1) != "s" || chained(null, 1) != 1 || chained(null, null) != 2.0) return "chained"
    if (branchRun(null, true) != Unit || branchRun(null, false) != "x") return "branch run"
    if (nested("s") != "s" || nested(null) != 0) return "nested"

    val counter = Counter()
    if (valueOrRun("a", counter) != "a") return "left"
    if (valueOrRun(null, counter) != 0) return "right"
    if (counter.count != 1) return "count ${counter.count}"
    if (lambdaArgument(null) != 3) return "lambda argument"
    if (branch(null, true, counter) != Unit || branch(null, false, counter) != "x") return "branch"
    if (entry(null, true, counter) != Unit || entry(null, false, counter) != "x") return "entry"
    if (counter.count != 3) return "bumped ${counter.count}"

    return if (list(null) == 0 && long(null) == 3L && length(null) == 2) "OK" else "fail"
}
