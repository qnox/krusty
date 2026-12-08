// A cast that completes proves its operand the cast type, which carries everything an earlier
// proof about it said: after `val m = list as MutableList<String>`, `list[0]` reads a String, and
// a concatenation appends it as one, rather than as the capture of `MutableList<*>`'s star.
fun box(): String {
    val list: List<String> = mutableListOf("O", "K")
    if (list !is MutableList<*>) return "FAIL not a MutableList"
    val mutable = list as MutableList<String>
    if (mutable.size != 2) return "FAIL size"
    return list[0] + list[1]
}
