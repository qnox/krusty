class Holder(val base: Int) { fun shift(x: Int) = base + x }
fun sinkAny(value: Any?) = value
fun sinkFunction(function: (Int) -> Int) = function
fun make() = Holder(10)
fun toAny() = sinkAny(make()::shift)
fun toFunction() = sinkFunction(make()::shift)
fun throughReference(): Int { val shift = make()::shift; return shift(1) }
fun unboundToAny() = sinkAny(Holder::shift)
fun throughFunction(): Any { val shift: (Int) -> Int = make()::shift; return shift }
fun returned() = make()::shift
fun box(): String {
    @Suppress("UNCHECKED_CAST")
    val any = toAny() as (Int) -> Int
    val sum = any(1) + toFunction()(2) + throughReference() + returned()(4)
    return if (sum == 48 && unboundToAny() != null && throughFunction() != null) "OK" else "$sum"
}
