sealed interface Shape
class Circle(val r: Int) : Shape
class Square(val side: Int) : Shape
var calls = 0
fun next(): Shape { calls++; return if (calls == 1) Square(3) else Circle(9) }
fun area(): Int = when (next()) {
    is Circle -> 1
    is Square -> 2
}
fun named(): String = when (next()) {
    is Circle -> "circle"
    else -> "other"
}
fun negated(): String = when (next()) {
    !is Circle -> "other"
    else -> "circle"
}
var numberReads = 0
fun number(): Int { numberReads++; return 2 }
fun ranged(): Int = when (number()) {
    in 1..3 -> 7
    else -> 0
}
fun outside(): Int = when (number()) {
    !in 4..6 -> 8
    else -> 0
}
class Holder {
    var reads = 0
    val shape: Shape get() { reads++; return Square(reads) }
    fun side(): Int = when (val s = shape) {
        is Circle -> s.r
        is Square -> s.side
    }
    fun kind(): Int = when (shape) {
        is Circle -> 1
        is Square -> 2
    }
}
fun box(): String {
    val first = area()
    if (first != 2 || calls != 1) return "area $first after $calls calls"
    calls = 0
    val second = named()
    if (second != "other" || calls != 1) return "named $second after $calls calls"
    calls = 0
    val third = negated()
    if (third != "other" || calls != 1) return "negated $third after $calls calls"
    val ranged = ranged()
    if (ranged != 7 || numberReads != 1) return "ranged $ranged after $numberReads reads"
    numberReads = 0
    val outside = outside()
    if (outside != 8 || numberReads != 1) return "outside $outside after $numberReads reads"
    val holder = Holder()
    val side = holder.side()
    if (side != 1 || holder.reads != 1) return "side $side after ${holder.reads} reads"
    val kind = holder.kind()
    if (kind != 2 || holder.reads != 2) return "kind $kind after ${holder.reads} reads"
    return "OK"
}
