// `Array.asList()` is a view of the array: a write to the array shows in the list, and the list
// compares, hashes and prints as any list of those elements.
fun box(): String {
    val array = arrayOf("a", "b", null)
    val view = array.asList()
    array[0] = "z"
    if (view[0] != "z") return "the view missed a write to the array: ${view[0]}"
    if (view.size != 3) return "size ${view.size}"
    if (view != listOf("z", "b", null)) return "not equal to the same elements"
    if (view.hashCode() != listOf("z", "b", null).hashCode()) return "hash code differs"
    if (view.toString() != "[z, b, null]") return "prints as $view"
    if (view.indexOf(null) != 2 || !view.contains("b")) return "search"
    if (view.subList(1, 3) != listOf("b", null)) return "subList ${view.subList(1, 3)}"
    var seen = ""
    for (element in view) seen += element
    if (seen != "zbnull") return "iteration $seen"
    return "OK"
}
