import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

sealed class Box<out A> {
    class Full<A>(val value: A) : Box<A>()
    object Empty : Box<Nothing>()

    @OptIn(ExperimentalContracts::class, kotlin.contracts.ExperimentalExtendedContracts::class)
    inline fun isFull(predicate: (A) -> Boolean): Boolean {
        contract {
            returns(true) implies (this@Box is Full<A>)
            callsInPlace(predicate, InvocationKind.AT_MOST_ONCE)
            (this@Box is Full<A>) holdsIn predicate
        }
        return this is Full<A> && predicate(value)
    }
}

fun box(): String {
    val full: Box<String> = Box.Full("x")
    if (!full.isFull { it == "x" }) return "fail full"
    val empty: Box<String> = Box.Empty
    if (empty.isFull { true }) return "fail empty"
    return "OK"
}
