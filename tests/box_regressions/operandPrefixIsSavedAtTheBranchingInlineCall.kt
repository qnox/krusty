class Holder(val label: String, val values: List<Double>, val tail: String)

fun label(name: String): String = name

fun join(head: String, values: List<Double>): String = head + values

fun join3(head: String, values: List<Double>, tail: String): String = head + values + tail

fun viaCall(source: List<Int>): String = join(label("a"), source.map { it.toDouble() })

fun viaCallWithTail(source: List<Int>): String =
    join3(label("a"), source.map { it.toDouble() }, label("c"))

fun viaConstructor(source: List<Int>): Holder =
    Holder(label("a"), source.map { it.toDouble() }, label("c"))

fun viaCastingLambda(source: Array<*>): Holder =
    Holder(
        label = label("a"),
        values = source.map { (it as Number).toDouble() },
        tail = label("c"),
    )

fun box(): String {
    if (viaCall(listOf(1, 2)) != "a[1.0, 2.0]") return "Fail call"
    if (viaCallWithTail(listOf(1)) != "a[1.0]c") return "Fail tail"
    val holder = viaConstructor(listOf(3))
    if (holder.label + holder.values + holder.tail != "a[3.0]c") return "Fail constructor"
    if (viaCastingLambda(arrayOf(4, 5)).values != listOf(4.0, 5.0)) return "Fail cast"
    return "OK"
}
