// WITH_STDLIB
// LANGUAGE: +ContextParameters
// An inline function wraps its crossinline parameter in another lambda. Callers in a second file
// pass lambdas that call a function with a context parameter, once and twice per expansion.
// FILE: wrap.kt
context(name: String)
fun greeting() = "O" + name

fun evaluate(block: () -> String) = block()

inline fun deferred(crossinline block: () -> String) = evaluate { block() }

inline fun twice(crossinline block: () -> String) = evaluate { block() + block() }

// FILE: use.kt
context(_: String)
fun once() = deferred { greeting() }

context(_: String)
fun doubled() = twice { greeting() }

fun box(): String {
    val doubledText = context("k") { doubled() }
    if (doubledText != "OkOk") return "Fail doubled: $doubledText"
    return context("K") { once() }
}
