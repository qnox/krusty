// WITH_STDLIB
typealias HM<Kt, Vt> = HashMap<Kt, Vt>

fun <K, V, M : MutableMap<K, MutableList<V>>> updateMap(map: M, k: K, v: V): M {
    map[k] = mutableListOf(v)
    return map
}

val firstTeamValue = updateMap(HM(), "a", "b")["a"]?.joinToString()
val secondTeamValue = updateMap(HashMap(), "a", "b")["a"]?.joinToString()

fun box(): String {
    if (firstTeamValue != "b") return "FAIL 1: $firstTeamValue"
    if (secondTeamValue != "b") return "FAIL 2: $secondTeamValue"
    return "OK"
}
