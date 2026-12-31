// MODULE: lib
// An inline member whose lambda argument captures a `var` that nothing has initialized yet, as a
// state holder does around its lock: the lambda's cell stays the one shared cell, so the lambda's
// write reaches it and no boxed `Int` value is written through.
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

@OptIn(ExperimentalContracts::class)
inline fun <T> locked(action: () -> T): T {
    contract { callsInPlace(action, InvocationKind.EXACTLY_ONCE) }
    return action()
}

class Counter {
    var current = 0

    inline fun advance(): Int {
        var seen: Int
        locked { seen = current }
        locked { current = seen + 1 }
        return seen
    }
}

// MODULE: main(lib)
fun box(): String {
    val counter = Counter()
    val first = counter.advance()
    val second = counter.advance()
    val zero: Any = 0
    if (first != 0 || second != 1) return "advanced $first, $second"
    if (zero != 0) return "boxed zero became $zero"
    return if (counter.current == 2) "OK" else "current ${counter.current}"
}
