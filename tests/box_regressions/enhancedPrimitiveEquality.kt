fun box(): String {
    val list = ArrayList<Int>()
    list.add(9)
    if (list[0] != 9) return "list element"
    if (list[0] == 8) return "list element equal to another"
    val map = HashMap<String, Int>()
    map["a"] = 7
    if (map.get("a") != 7) return "map value"
    if (map.get("missing") == 7) return "absent map value equals a number"
    if (map.get("missing") != null) return "absent map value is not null"
    return "OK"
}
