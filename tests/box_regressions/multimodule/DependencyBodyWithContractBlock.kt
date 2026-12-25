// A dependency function whose body starts with a `contract { .. }` block: the block describes the
// function to the compiler and does no work at run time, so the body that runs is the statements
// after it. Both builder forms are covered, `callsInPlace` and `returns() implies`.
// MODULE: lib
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

@OptIn(ExperimentalContracts::class)
fun <T> applyOnce(value: T, block: (T) -> String): String {
    contract {
        callsInPlace(block, InvocationKind.EXACTLY_ONCE)
    }
    return block(value) + "!"
}

@OptIn(ExperimentalContracts::class)
fun isLong(text: String?): Boolean {
    contract {
        returns(true) implies (text != null)
    }
    return text != null && text.length > 3
}

class Counter {
    var calls = 0
        private set

    @OptIn(ExperimentalContracts::class)
    fun count(block: () -> Unit): Int {
        contract {
            callsInPlace(block, InvocationKind.AT_LEAST_ONCE)
        }
        block()
        calls += 1
        return calls
    }
}

// MODULE: main(lib)
fun box(): String {
    val applied = applyOnce("a") { it + "b" }
    if (applied != "ab!") return "applyOnce $applied"
    if (isLong("abc") || !isLong("abcd") || isLong(null)) return "isLong"
    val counter = Counter()
    var runs = 0
    counter.count { runs += 1 }
    return if (counter.count { runs += 1 } == 2 && runs == 2) "OK" else "count ${counter.calls} $runs"
}
