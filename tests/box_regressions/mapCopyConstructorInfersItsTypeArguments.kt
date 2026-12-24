// A copy constructor infers its type arguments from the map it copies. On the JVM that constructor
// is Java's, so kotlinc infers flexible arguments (`LinkedHashMap<String!, Int!>`) and the loops
// below read their elements without a null check.

fun keys(map: LinkedHashMap<String, Int>): String {
    val copy = LinkedHashMap(map)
    var result = ""
    for (key in copy.keys) {
        result += key
    }
    return result
}

fun values(map: Map<String, Int>): Int {
    val copy = HashMap(map)
    var sum = 0
    for (value in copy.values) {
        sum += value
    }
    return sum
}

fun iterate(list: List<String>): String {
    val copy = ArrayList(list)
    var result = ""
    val iterator = copy.iterator()
    while (iterator.hasNext()) {
        val element = iterator.next()
        result += element.length
    }
    return result
}

fun box(): String {
    val map = linkedMapOf("a" to 1, "bb" to 2)
    if (keys(map) != "abb") return "Fail keys: ${keys(map)}"
    if (values(map) != 3) return "Fail values: ${values(map)}"
    if (iterate(listOf("x", "yy")) != "12") return "Fail iterate: ${iterate(listOf("x", "yy"))}"
    return "OK"
}
