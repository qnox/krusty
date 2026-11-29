// RETURN_VALUE_CHECKER_MODE: FULL
// WITH_STDLIB

@file:MustUseReturnValues

class Counter {
    var calls: Int = 0

    fun next(): Int = ++calls

    @IgnorableReturnValue
    fun advance(): Int = ++calls
}

fun box(): String {
    val counter = Counter()
    counter.next()
    val _ = counter.next()
    counter.advance()
    return if (counter.calls == 3) "OK" else "wrong count"
}
