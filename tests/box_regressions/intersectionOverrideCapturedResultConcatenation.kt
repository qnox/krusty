// `MutableList<*>.get` returns the captured `*`, which no other result is below, so the
// intersection override of `List<String> & MutableList<*>` returns `String` intersected with that
// capture. Its value is a `String` wherever one is required (a `plus` receiver, a member call, a
// declared `String`) and is otherwise concatenated as the intersection it is.
fun added(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    return list[0] + list[1]
}

fun appendedToLiteral(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    return "a" + list[1]
}

fun calledPlus(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    return list[0].plus(list[1])
}

fun receiverOnly(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    return list[1] + "x"
}

fun templated(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    return "${list[0]}${list[1]}b"
}

fun single(list: List<String>): String {
    if (list !is MutableList<*>) return "not mutable"
    return "${list[1]}"
}

fun length(list: List<String>): Int {
    if (list !is MutableList<*>) return -1
    return list[1].length
}

fun box(): String {
    val list = mutableListOf("O", "K")
    if (added(list) != "OK") return "FAIL added: ${added(list)}"
    if (appendedToLiteral(list) != "aK") return "FAIL appendedToLiteral: ${appendedToLiteral(list)}"
    if (calledPlus(list) != "OK") return "FAIL calledPlus: ${calledPlus(list)}"
    if (receiverOnly(list) != "Kx") return "FAIL receiverOnly: ${receiverOnly(list)}"
    if (templated(list) != "OKb") return "FAIL templated: ${templated(list)}"
    if (single(list) != "K") return "FAIL single: ${single(list)}"
    if (length(list) != 1) return "FAIL length: ${length(list)}"
    return "OK"
}
