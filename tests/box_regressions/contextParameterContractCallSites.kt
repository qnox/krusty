// LANGUAGE: +ContextParameters
@file:OptIn(kotlin.contracts.ExperimentalContracts::class)

import kotlin.contracts.*

context(label: String?)
fun both(value: String?) {
    contract {
        returns() implies (value != null)
    }
    if (value == null) throw IllegalStateException("null value")
}

context(label: String?)
inline fun twice(first: () -> Unit, second: () -> Unit) {
    contract {
        callsInPlace(first, InvocationKind.EXACTLY_ONCE)
        callsInPlace(second, InvocationKind.EXACTLY_ONCE)
    }
    first()
    second()
}

fun lengthAfterCheck(value: String?, label: String?): Int =
    with(label) {
        both(value)
        value.length
    }

fun initializedInLambdas(): String =
    with("context" as String?) {
        val first: String
        val second: String
        twice({ first = "O" }, { second = "K" })
        first + second
    }

fun box(): String {
    if (lengthAfterCheck("abc", null) != 3) return "fail length"
    return initializedInLambdas()
}
