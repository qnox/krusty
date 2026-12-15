fun widerParameter(q: (Any) -> Int): (String) -> Int = q
fun narrowerResult(q: (Int) -> String): (Int) -> CharSequence = q
fun nullableResult(q: (Int) -> String): (Int) -> String? = q
fun starParameter(q: (Int) -> String): (Nothing) -> Any? = q

fun box(): String {
    if (widerParameter { it.hashCode() }("a") != "a".hashCode()) return "wider"
    if (narrowerResult { "r" }(1) != "r") return "narrower"
    if (nullableResult { "n" }(1) != "n") return "nullable"
    return "OK"
}
