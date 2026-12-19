// An inlined higher-order call still crosses the erased `FunctionN` result boundary: its lambda
// body produces the primitive carrier, while `invoke` promises `Object`. The adapter chosen for
// that boundary must retain the lambda's semantic unsigned type instead of boxing the carrier as
// its signed JVM wrapper. The following generic read then exercises the matching unbox direction.

fun box(): String = if (listOf(5u).map { it }.first().toString() == "5") "OK" else "bad"
