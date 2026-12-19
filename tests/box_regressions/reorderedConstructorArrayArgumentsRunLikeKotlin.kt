class Element
class ArrayHolder(val first: String, val second: Array<Element>)
fun make(): ArrayHolder {
    return ArrayHolder(second = arrayOf(Element()), first = "OK")
}
fun box(): String {
    val value = make()
    return if (value.first == "OK" && value.second.size == 1) "OK" else "bad"
}
