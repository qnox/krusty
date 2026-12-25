// WITH_STDLIB

fun <T> produce(factory: () -> T): T = factory()

fun box(): String {
    val map: MutableMap<String, Int> = produce<MutableMap<String, Int>>(::hashMapOf)
    map["k"] = 11
    val list: MutableList<String> = produce<MutableList<String>>(::mutableListOf)
    list.add("v")
    val sorted: MutableList<Int> = produce<MutableList<Int>>(::arrayListOf)
    sorted.add(2)
    return if (map.getValue("k") + list.size + sorted.size == 13) "OK" else "bad"
}
