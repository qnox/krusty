class Holder<T>(val item: T)
fun <T, S> order(beta: Holder<S>, alpha: Holder<T>, gamma: Int, delta: String): String {
fun readsBetaFirst(): String = "" + beta.item + alpha.item
fun first(): T = alpha.item
fun callsFirst(): String = "" + first() + beta.item
fun lambdaInPlace(): String {
val read = { "" + gamma + alpha.item }
return read() + beta.item
}
fun withDefault(p: String = delta): String = p + beta.item
fun last(): Int = gamma
fun calls(): String = delta + last() + first()
fun declaresFirst(): String {
fun inner(): T = alpha.item
return "" + beta.item + inner()
}
return readsBetaFirst() + callsFirst() + lambdaInPlace() + withDefault() + calls() +
declaresFirst()
}
fun box(): String =
if (order(Holder("b"), Holder("a"), 1, "d") == "baab1abdbd1aba") "OK" else "fail"
