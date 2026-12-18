object Marker
var counter = 0
val shared = 3
fun next(): Int { counter += 1; return counter }
fun take(first: Int, second: Any?): Int = first
class Holder(val label: String) {
    fun pass(): Int = take(second = this, first = next())
    fun member(): Int = label.length
}
fun make(): Holder { counter += 100; return Holder("m") }
open class Base(val first: Int, val second: Any?) {
    constructor(label: String, first: Int) : this(second = next() + 1, first = first + label.length)
}
class Derived : Base(second = next() + 1, first = next())
class Delegating : Base("y", next())
fun references(): Int {
    var total = take(second = make()::member, first = next())
    total += take(second = Holder::member, first = next())
    return total
}
fun reordered(parameter: Int): Int {
    val fixed = "v"
    var changing = "w"
    changing += "x"
    var total = take(second = "n", first = next())
    total += take(second = fixed, first = next())
    total += take(second = changing, first = next())
    total += take(second = parameter, first = next())
    total += take(second = Marker, first = next())
    total += take(second = null, first = next())
    total += take(second = 1 + 2, first = next())
    total += take(second = "x$fixed", first = next())
    total += take(second = { parameter }, first = next())
    total += take(second = String::class, first = next())
    total += take(second = shared, first = next())
    total += take(second = 'c', first = next())
    total += references()
    total += Derived().first + Delegating().first
    return total + Holder("h").pass()
}
fun box(): String {
    val total = reordered(4)
    return if (total == 658 && counter == 119) "OK" else "$total,$counter"
}
