fun take(p: Pair<Any, Set<Any>>): Int = p.second.size
fun <B> inferred() = take("OK" to emptySet())
fun <T, B> declared(): Int = take("OK" to emptySet())
fun box(): String {
if (inferred<Int>() != 0) return "FAIL inferred"
if (declared<Int, String>() != 0) return "FAIL declared"
return "OK"
}
