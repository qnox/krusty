// A cast takes its operand as `Any?`: a smart-cast local is cast from its own value, which kotlinc
// reads again after the null check rather than keeping the checked operand.
fun describe(value: Any?): String {
    if (value !is CharSequence) return "other"
    return (value as String).uppercase()
}

fun asMutable(list: List<String>?): MutableList<String> {
    if (list !is MutableList<*>) return mutableListOf()
    return list as MutableList<String>
}

fun box(): String {
    val shared = arrayListOf("O")
    asMutable(shared).add("K")
    if (shared[0] + shared[1] != "OK") return "FAIL nullable parameter"
    val list: List<String> = mutableListOf("O")
    if (list !is MutableList<*>) return "FAIL not a MutableList"
    (list as MutableList<String>).add("K")
    if (describe("ok") != "OK") return "FAIL describe"
    if (describe(1) != "other") return "FAIL other"
    return list[0] + list[1]
}
