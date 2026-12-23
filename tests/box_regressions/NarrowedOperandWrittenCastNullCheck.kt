import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

class Deny(val rule: String)

@OptIn(ExperimentalContracts::class)
fun Any?.requireDeny() {
    contract { returns() implies (this@requireDeny is Deny) }
    check(this is Deny)
}

@OptIn(ExperimentalContracts::class)
inline fun <reified T> Any?.requireType() {
    contract { returns() implies (this@requireType is T) }
    check(this is T)
}

fun afterContract(o: Any?): String {
    val r = o
    r.requireDeny()
    return (r as Deny).rule
}

fun afterReifiedContract(o: Any?): String {
    val r = o
    r.requireType<Deny>()
    return (r as Deny).rule
}

fun afterNullableTest(o: Any?): String {
    val r = o
    if (r is Deny?) return (r as Deny).rule
    return "other"
}

fun afterNullableSupertypeTest(o: CharSequence?): String {
    val r = o
    if (r is String?) return (r as String)
    return "other"
}

fun box(): String {
    if (afterContract(Deny("a")) != "a") return "FAIL contract"
    if (afterReifiedContract(Deny("b")) != "b") return "FAIL reified contract"
    if (afterNullableTest(Deny("c")) != "c") return "FAIL nullable test"
    if (afterNullableSupertypeTest("d") != "d") return "FAIL supertype test"
    return "OK"
}
