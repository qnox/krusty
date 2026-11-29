// LANGUAGE: +ContextParameters
@file:OptIn(kotlin.contracts.ExperimentalContracts::class)

import kotlin.contracts.*

class Holder {
    val value: Int

    init {
        compute { value = it }
    }

    context(any: Any)
    inline fun compute(block: (Int) -> Unit) {
        contract {
            callsInPlace(block, InvocationKind.EXACTLY_ONCE)
        }
    }
}

context(any: Any)
inline fun twice(first: () -> Unit, second: () -> Unit) {
    contract {
        callsInPlace(first, InvocationKind.AT_LEAST_ONCE)
        callsInPlace(second, InvocationKind.AT_MOST_ONCE)
    }
    first()
}

context(first: String?, second: String?)
fun both(third: String?, fourth: String?) {
    contract {
        returns() implies (second != null && third != null)
    }
}

fun box(): String {
    Holder()
    return "OK"
}
