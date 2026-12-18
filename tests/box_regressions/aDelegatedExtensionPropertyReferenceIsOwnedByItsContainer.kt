// A delegated extension property's `KProperty` names the property's container as its owner: the
// file facade of a top-level property and the enclosing class of a member. The extension
// receiver's classifier is not a container, and `IntArray` has no class to load.
class Slot(val index: Int) {
    operator fun getValue(thisRef: IntArray, property: Any?): Int = thisRef[index]
}
val IntArray.second by Slot(1)
class Scaled(val factor: Int) {
    operator fun Long.getValue(thisRef: IntArray, property: Any?): Int = thisRef[toInt()] * factor
    val IntArray.first by 0L
    fun read(values: IntArray) = values.first
}
fun box(): String {
    val values = IntArray(2)
    values[0] = 3
    values[1] = 4
    if (values.second != 4) return "top-level"
    if (Scaled(10).read(values) != 30) return "member"
    return "OK"
}
